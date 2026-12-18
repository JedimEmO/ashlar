//! Offline compiler for `.bodypack` canonical parametric humanoid bundles.
//!
//! Supports:
//! - `pack-anny`: Compiles upstream Apache-2.0 `naver/anny` + CC0 `MakeHuman`
//!   `hm08` (`base.obj`, 53-bone `rig.game_engine.json` + `weights.game_engine.json`,
//!   macro phenotype cube, sculpt targets, and all 54 CC0 `faceunits01` `ARKit`
//!   facial expressions) into a single compact zstd-compressed `.bodypack`.
//! - `pack-synthetic`: Compiles the built-in procedural humanoid fixture.
//! - `inspect`: Verifies BLAKE3 integrity and prints `.bodypack` statistics.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
use ashlar_people_packer::{gltf_pack, lookdev};
mod fit;
mod recipe;
mod review;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use ashlar_people::{
    AuxSubmeshTemplate, BodyPack, BodyRegion, BoneTemplate, CanonicalMesh, ColliderTemplate,
    EyeTemplate, FrameRule, HeadSwapSpec, HeightPolicy, LandmarkRule, MorphCategory,
    MorphTargetDef, RegionDef, SliderDef, SliderRule, SocketId, SocketTemplate,
    build_synthetic_pack, decode_body_pack, encode_body_pack, ensure_hero_rig, infer_bone_role,
    normalize_weights, populate_standard_landmarks,
};
use clap::{Parser, Subcommand};
use flate2::read::GzDecoder;
use glam::{Quat, Vec2, Vec3};
use serde::Deserialize;

#[derive(Parser)]
#[command(
    name = "ashlar-people-packer",
    about = "Compile and inspect .bodypack humanoid packs"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Render front, side and back fitting views from an assembled wardrobe.
    Review(review::ReviewArgs),
    /// Pack the built-in procedural synthetic humanoid fixture into a compressed `.bodypack`.
    PackSynthetic {
        /// Output `.bodypack` path.
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Compile upstream `naver/anny` (`CC0` `MakeHuman` `hm08` + `Apache-2.0` ANNY + `CC0` `faceunits01`).
    PackAnny {
        /// Root directory of a cloned `naver/anny` repository (containing `src/anny/data/`).
        #[arg(long)]
        anny_dir: PathBuf,
        /// Output `.bodypack` path.
        #[arg(short, long)]
        out: PathBuf,
        /// Synthesize `HeroRig` twist, jaw, and eye bones into the compiled pack.
        #[arg(long)]
        hero_rig: bool,
    },
    /// Compile any Blender / glTF 2.0 (`.glb` or `.gltf`) character into an open-schema `.bodypack` v3.
    PackGltf {
        /// Path to source `.glb` or `.gltf` file.
        #[arg(long)]
        glb: PathBuf,
        /// Optional `.bodypack.ron` sidecar manifest declaring sliders, regions, sockets, and landmarks.
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Independent versioned RON catalogue of cuts for the measured scalp.
        #[arg(long, requires = "manifest")]
        grooms: Option<PathBuf>,
        /// Output `.bodypack` path.
        #[arg(short, long)]
        out: PathBuf,
        /// Synthesize `HeroRig` twist, jaw, and eye bones if absent.
        #[arg(long)]
        hero_rig: bool,
    },
    /// Cook a `.bodypack` into a `.body` with clips read from `.glb`, `.gltf` or `.bvh`
    /// files: a character compiled by `pack-gltf` cooked with its own animations, which
    /// a game spawns with `PersonBody`.
    ///
    /// A pack with parts is cooked as a body, a `.garment` for each part and a `.person`
    /// that names the body and what it wears, all beside the body and named after it. A
    /// game spawns that with `PersonFile`.
    CookCharacter {
        /// The `.bodypack` to cook.
        #[arg(long)]
        pack: PathBuf,
        /// A file of clips: every animation of a glTF, or a `.bvh` named after its file.
        /// Given more than once for more files.
        #[arg(long = "clip")]
        clips: Vec<PathBuf>,
        /// The name of a clip that loops. Given more than once for more clips.
        #[arg(long = "loop")]
        looped: Vec<String>,
        /// Height in metres, for a pack that normalises its height to the person's.
        #[arg(long)]
        height: Option<f32>,
        /// How much of it is cooked: `street` for a person met a few metres off, whose
        /// small parts cast no shadow and who has pieces to be drawn from far off;
        /// `portrait` for one who fills the frame, every part casting and no far pieces.
        #[arg(long, value_enum, default_value_t = CookDetail::Street)]
        detail: CookDetail,
        /// A part the character wears, by its name in the pack. Given more than once for
        /// more parts. With none given, it wears the first part the pack declares for
        /// each slot. Every part is cooked either way, so a game can change what is worn.
        #[arg(long = "wear")]
        wears: Vec<String>,
        /// A garment of the library's wardrobe to cut for it, as `SLOT=STYLE`: `torso`,
        /// `legs`, `belt`, `footwear`, `cloak`, `armor` or `hands`, and a style of that
        /// slot such as `torso=Tunic`. The body must have the measures a garment is cut
        /// to. Give it once for each garment.
        #[arg(long = "garb")]
        garbs: Vec<String>,
        /// The character as a RON `CharacterSpec`: its height, the pack's sliders and its
        /// dyes. `--height`, `--slider` and `--dye` then change what it says.
        #[arg(long)]
        spec: Option<PathBuf>,
        /// The person whose head the character has, as a RON `CharacterSpec`, for a pack
        /// that says where its head leaves its body. With none given the head is the
        /// character's own.
        #[arg(long)]
        head_spec: Option<PathBuf>,
        /// A slider of the pack and its value, as `NAME=VALUE`. Given more than once for
        /// more sliders.
        #[arg(long = "slider")]
        sliders: Vec<String>,
        /// A colour of the character, as `NAME=COLOUR`: a dye the pack declares or one of
        /// its materials, and the colour its surfaces are to be on average, as `#rrggbb`
        /// or as three linear numbers `r,g,b`. Given more than once for more colours.
        #[arg(long = "dye")]
        dyes: Vec<String>,
        /// Output `.body` path.
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Cook people cast on a `.bodypack` from a table of roles: for each a `.body`, a
    /// `.garment` for each part they wear and a `.person`, named after the person, in
    /// one directory. A role draws the pack's sliders, its dyes and what is worn from a
    /// seed, so a table and a list of seeds is a crowd on one character.
    CookCast(CastAsk),
    /// Scan a skinned garment for seam gaps and surface intersections.
    ScanFit(fit::Ask),
    /// Upgrade a legacy `.bodypack` v2 archive to `.bodypack` v3 (optionally adding `HeroRig` bones).
    UpgradePack {
        /// Existing `.bodypack` file.
        #[arg(long)]
        input: PathBuf,
        /// Output `.bodypack` v3 path.
        #[arg(short, long)]
        out: PathBuf,
        /// Synthesize `HeroRig` twist, jaw, and eye bones into the upgraded pack.
        #[arg(long)]
        hero_rig: bool,
    },
    /// Inspect an existing `.bodypack` archive and verify its BLAKE3 integrity, or say
    /// what a cooked `.body` holds: its parts, materials, maps and clips.
    Inspect {
        /// Path to a `.bodypack` or a `.body` file.
        path: PathBuf,
        /// Also list the names of the pack's morphs, sliders and landmarks, or of a
        /// body's bones and each part's shapes.
        #[arg(long)]
        list: bool,
        /// Where a body's bones are in a pose of one of its clips, `NAME@SECONDS`, in
        /// metres from its feet: what the clip alone makes, before a game holds a foot
        /// down or turns a head. Give it more than once to see how far each bone moved
        /// from the first.
        #[arg(long, value_name = "CLIP@SECONDS")]
        pose: Vec<String>,
        /// With `--pose`: hold the feet that are down as a game does, the poses played in
        /// the order given, and say how far that moves and turns each bone from where the
        /// clip alone has it.
        #[arg(long, requires = "pose")]
        held: bool,
    },
    /// Write a character's baked skin, eye and brow maps as PNG files for inspection.
    Textures {
        /// Character recipe JSON, such as `assets/people/portraits/june.json`.
        character: PathBuf,
        /// Output directory.
        #[arg(short, long, default_value = "out/textures")]
        out_dir: PathBuf,
        /// Path to the `.bodypack` file.
        #[arg(long, default_value = "assets/people/canonical.bodypack")]
        pack: PathBuf,
        /// Edge length of the skin maps in texels.
        #[arg(long, default_value_t = 2048)]
        size: u32,
    },
    /// Render offline look-dev portraits & full-body outfit showcases (`out/lookdev_*.png`).
    Lookdev {
        /// Path to `.bodypack` file (defaults to `assets/people/canonical.bodypack`).
        #[arg(default_value = "assets/people/canonical.bodypack")]
        pack: PathBuf,
        /// Output directory for rendered PNG portraits.
        #[arg(short, long, default_value = "out")]
        out_dir: PathBuf,
        /// Only render the full-body & bust clothing/armour/cloak look-dev showcase.
        #[arg(long)]
        outfits_only: bool,
    },
}

/// The detail `cook-character` cooks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum CookDetail {
    /// `PeopleDetail::STREET`.
    Street,
    /// Street rig and animation, with 512 texel garment maps for conversations.
    Dialogue,
    /// `PeopleDetail::PORTRAIT`.
    Portrait,
}

/// What `cook-character` is asked for.
struct CookAsk<'a> {
    pack: &'a Path,
    clips: &'a [PathBuf],
    looped: &'a [String],
    height: Option<f32>,
    detail: CookDetail,
    wears: &'a [String],
    garbs: &'a [String],
    spec: Option<&'a Path>,
    head_spec: Option<&'a Path>,
    sliders: &'a [String],
    dyes: &'a [String],
    out: &'a Path,
}

/// The character `ask` describes: its spec file or the default, then its height, its
/// sliders and its dyes.
fn asked_spec(ask: &CookAsk<'_>) -> Result<ashlar_people::CharacterSpec> {
    let mut spec = match ask.spec {
        Some(path) => {
            let text = fs::read_to_string(path)
                .with_context(|| format!("reading the spec {}", path.display()))?;
            ron::from_str(&text).with_context(|| format!("parsing the spec {}", path.display()))?
        }
        None => ashlar_people::CharacterSpec::default(),
    };
    if let Some(height) = ask.height {
        spec.phenotype.height_m = height;
    }
    for slider in ask.sliders {
        let (name, value) = slider
            .split_once('=')
            .with_context(|| format!("the slider `{slider}` is not NAME=VALUE"))?;
        let value: f32 = value.trim().parse().with_context(|| {
            format!("the slider `{name}` is given `{value}`, which is no number")
        })?;
        spec.sliders.insert(name.trim().to_owned(), value);
    }
    for dye in ask.dyes {
        let (name, colour) = dye
            .split_once('=')
            .with_context(|| format!("the dye `{dye}` is not NAME=COLOUR"))?;
        spec.dyes
            .insert(name.trim().to_owned(), colour_of(colour.trim())?);
    }
    Ok(spec)
}

/// A colour written `#rrggbb`, as a screen shows it, or as three linear numbers `r,g,b`:
/// linear either way.
fn colour_of(text: &str) -> Result<[f32; 3]> {
    if let Some(hex) = text.strip_prefix('#') {
        let value = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6);
        let value = value.with_context(|| format!("`{text}` is not a colour as #rrggbb"))?;
        return Ok([16, 8, 0].map(|shift| {
            let c = ((value >> shift) & 0xff) as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }));
    }
    let channels: Vec<f32> = text
        .split(',')
        .map(|channel| channel.trim().parse())
        .collect::<Result<_, _>>()
        .with_context(|| format!("`{text}` is not a colour as #rrggbb or as r,g,b"))?;
    <[f32; 3]>::try_from(channels)
        .ok()
        .with_context(|| format!("`{text}` is not three numbers"))
}

/// The clips of each of `clips`, a glTF's or a BVH's, those named in `looped` looping.
fn read_clips(
    clips: &[PathBuf],
    looped: &[String],
) -> Result<Vec<ashlar_people_bake::ImportedClip>> {
    use ashlar_people_bake::ImportedClip;
    let mut imported = Vec::new();
    for path in clips {
        let read = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let found = match path.extension().and_then(|e| e.to_str()) {
            Some("glb" | "gltf") => ashlar_people_anim::from_gltf(&read, 30.0)
                .with_context(|| format!("the clips of {}", path.display()))?,
            Some("bvh") => {
                let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("clip");
                let text = std::str::from_utf8(&read)
                    .with_context(|| format!("{} is not text", path.display()))?;
                vec![
                    ashlar_people_anim::from_bvh(name, text)
                        .with_context(|| format!("the clip of {}", path.display()))?,
                ]
            }
            _ => bail!("{} is not a .glb, .gltf or .bvh file", path.display()),
        };
        imported.extend(found.into_iter().map(|clip| ImportedClip {
            looped: looped.contains(&clip.name),
            clip,
        }));
    }
    Ok(imported)
}

impl CookDetail {
    const fn detail(self) -> ashlar_people_bake::PeopleDetail {
        match self {
            Self::Street => ashlar_people_bake::PeopleDetail::STREET,
            Self::Dialogue => ashlar_people_bake::PeopleDetail {
                garments: 512,
                ..ashlar_people_bake::PeopleDetail::STREET
            },
            Self::Portrait => ashlar_people_bake::PeopleDetail::PORTRAIT,
        }
    }
}

/// Cooks the pack `ask` names with its clips into a `.body`, and its parts into a
/// `.garment` each and a `.person` beside the body.
fn cook_character(ask: &CookAsk<'_>) -> Result<()> {
    use ashlar_people_bake::PeopleWorkshop;
    let bytes = fs::read(ask.pack).with_context(|| format!("reading {}", ask.pack.display()))?;
    let body_pack = decode_body_pack(&bytes)?;
    let imported = read_clips(ask.clips, ask.looped)?;
    let spec = asked_spec(ask)?;
    let workshop = PeopleWorkshop::new(body_pack, ask.detail.detail());
    let worn: Vec<&str> = workshop
        .pack()
        .worn(ask.wears)?
        .into_iter()
        .map(|part| part.name.as_str())
        .collect();
    // Every part is cooked, so a game can change what is worn.
    let parts: Vec<&str> = workshop
        .pack()
        .parts
        .iter()
        .map(|part| part.name.as_str())
        .collect();
    let garb = asked_garb(ask.garbs)?;
    let head = match ask.head_spec {
        Some(path) => {
            let text = fs::read_to_string(path)
                .with_context(|| format!("reading the head's spec {}", path.display()))?;
            Some(
                ron::from_str(&text)
                    .with_context(|| format!("parsing the head's spec {}", path.display()))?,
            )
        }
        None => None,
    };
    write_person(
        &workshop,
        &PersonAsk {
            spec: &spec,
            head: head.as_ref(),
            hair: ashlar_people_skin::HairStyle::Bald,
            worn: &worn,
            parts: &parts,
            garb: garb.as_ref(),
        },
        &imported,
        ask.out,
    )
}

/// One person of a pack, as [`write_person`] writes them.
struct PersonAsk<'a> {
    /// Who they are.
    spec: &'a ashlar_people::CharacterSpec,
    /// Whose head they have, where it is not their own.
    head: Option<&'a ashlar_people::CharacterSpec>,
    /// How their hair is cut, where the pack grows it.
    hair: ashlar_people_skin::HairStyle,
    /// The parts of the pack they wear.
    worn: &'a [&'a str],
    /// The parts of the pack cooked for them.
    parts: &'a [&'a str],
    /// The wardrobe's garments cut for them.
    garb: Option<&'a ashlar_people_wardrobe::WardrobeSpec>,
}

/// The wardrobe `garbs` asks for, each `SLOT=STYLE`, over nothing worn. `None` when
/// nothing is asked for.
fn asked_garb(garbs: &[String]) -> Result<Option<ashlar_people_wardrobe::WardrobeSpec>> {
    if garbs.is_empty() {
        return Ok(None);
    }
    let mut wardrobe = ashlar_people_wardrobe::WardrobeSpec::nothing();
    for garb in garbs {
        let (slot, style) = garb
            .split_once('=')
            .with_context(|| format!("`--garb {garb}` is not SLOT=STYLE"))?;
        let unknown = |error: ron::error::SpannedError| {
            anyhow::anyhow!("`{style}` is no style of the slot `{slot}`: {error}")
        };
        match slot {
            "torso" => wardrobe.torso = ron::from_str(style).map_err(unknown)?,
            "legs" => wardrobe.legs = ron::from_str(style).map_err(unknown)?,
            "belt" => wardrobe.belt = ron::from_str(style).map_err(unknown)?,
            "footwear" => wardrobe.footwear = ron::from_str(style).map_err(unknown)?,
            "cloak" => wardrobe.cloak = ron::from_str(style).map_err(unknown)?,
            "armor" => wardrobe.armor = ron::from_str(style).map_err(unknown)?,
            "hands" => wardrobe.hands = ron::from_str(style).map_err(unknown)?,
            _ => bail!(
                "`{slot}` is no slot of the wardrobe: torso, legs, belt, footwear, cloak, \
                 armor or hands"
            ),
        }
    }
    Ok(Some(wardrobe))
}

/// The head of `person`, where the workshop's pack says where its head leaves its body:
/// their own, or that of the person they are given the head of. A generated head has
/// the hair they are cast with, and a pack's own is in the shade of the hair they wear.
fn cooked_head(
    workshop: &ashlar_people_bake::PeopleWorkshop,
    person: &PersonAsk<'_>,
) -> Result<Option<ashlar_people::cooked::CookedHead>> {
    use ashlar_people::PackAbility;
    let pack = workshop.pack();
    if !pack.has(PackAbility::HeadSeam) {
        if person.head.is_some() {
            bail!(
                "`{}` has no head to give another's: {}",
                pack.name,
                PackAbility::HeadSeam.lacking()
            );
        }
        return Ok(None);
    }
    let theirs = person.head.unwrap_or(person.spec);
    Ok(Some(if pack.has(PackAbility::GeneratedFace) {
        workshop.cook_head(person.spec, theirs, person.hair, &[])?
    } else {
        workshop.cook_head_wearing(person.spec, theirs, person.worn)?
    }))
}

/// Writes `head` into `dir` as the head of the person called `stem`, and returns the
/// file's name and what [`share_maps`] did with its maps.
fn write_head(
    mut head: ashlar_people::cooked::CookedHead,
    stem: &str,
    dir: &Path,
) -> Result<(String, (usize, usize))> {
    let shared = share_maps(&mut head.drawn, dir)?;
    let file = format!("{stem}.{}", ashlar_people::cooked::HEAD_EXTENSION);
    let path = dir.join(&file);
    fs::write(&path, head.to_bytes()?).with_context(|| format!("writing {}", path.display()))?;
    println!(
        "  head: {} pieces and {} shapes, into {}",
        head.drawn.parts.len(),
        head.morph_names.len(),
        path.display()
    );
    Ok((file, shared))
}

/// Writes one person of the workshop's pack: their body at `out`, wearing what they
/// wear, and beside it and named after it a `.head` where the pack says where its head
/// leaves its body, a `.garment` for each part and each garment cut, and where there is
/// any of those a `.person` that names the body, the head and what is worn.
fn write_person(
    workshop: &ashlar_people_bake::PeopleWorkshop,
    person: &PersonAsk<'_>,
    imported: &[ashlar_people_bake::ImportedClip],
    out: &Path,
) -> Result<()> {
    let PersonAsk {
        spec,
        worn,
        parts,
        garb,
        ..
    } = *person;
    let pack = workshop.pack();
    let head = cooked_head(workshop, person)?;
    let dir = out.parent().unwrap_or_else(|| Path::new("."));
    let mut body = workshop.cook_body_wearing(spec, worn, &[], imported)?;
    let mut shared = share_maps(&mut body.drawn, dir)?;
    fs::write(out, body.to_bytes()?).with_context(|| format!("writing {}", out.display()))?;
    println!(
        "Cooked {} with {} bones, {} parts and the clips {:?} into {}",
        workshop.pack().name,
        body.bones.len(),
        body.drawn.parts.len(),
        body.clips
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        out.display()
    );
    if pack.parts.is_empty() && garb.is_none() && head.is_none() {
        return Ok(());
    }

    // Its parts beside it, and a recipe that names the body and what it wears.
    let (Some(stem), Some(body_file)) = (
        out.file_stem().and_then(|stem| stem.to_str()),
        out.file_name().and_then(|name| name.to_str()),
    ) else {
        bail!("{} has no name to call its parts after", out.display());
    };
    let file_of =
        |part: &str| format!("{stem}.{part}.{}", ashlar_people::cooked::GARMENT_EXTENSION);
    let under = person.head.unwrap_or(spec);
    for (part, mut garment) in parts
        .iter()
        .zip(workshop.cook_parts_under(spec, under, parts)?)
    {
        let more = share_maps(&mut garment.drawn, dir)?;
        shared = (shared.0 + more.0, shared.1 + more.1);
        let path = dir.join(file_of(part));
        fs::write(&path, garment.to_bytes()?)
            .with_context(|| format!("writing {}", path.display()))?;
        println!(
            "  part {part}: worn in `{}`, {} pieces, {} sways, into {}",
            garment.slot,
            garment.drawn.parts.len(),
            garment.drawn.sways.len(),
            path.display()
        );
    }
    // The library's garments cut for this body, worn over its own parts.
    let mut garments: Vec<String> = worn.iter().map(|part| file_of(part)).collect();
    if let Some(garb) = garb {
        for mut garment in workshop.cook_garments(spec, garb)? {
            let more = share_maps(&mut garment.drawn, dir)?;
            shared = (shared.0 + more.0, shared.1 + more.1);
            let file = file_of(&garment.slot);
            let path = dir.join(&file);
            fs::write(&path, garment.to_bytes()?)
                .with_context(|| format!("writing {}", path.display()))?;
            println!(
                "  garb {}: {} pieces, covering {:?}, into {}",
                garment.slot,
                garment.drawn.parts.len(),
                garment.covers,
                path.display()
            );
            garments.push(file);
        }
    }
    let head_file = match head {
        Some(head) => {
            let (file, more) = write_head(head, stem, dir)?;
            shared = (shared.0 + more.0, shared.1 + more.1);
            Some(file)
        }
        None => None,
    };
    let recipe = ashlar_people::cooked::PersonRecipe {
        body: body_file.to_owned(),
        head: head_file,
        garments,
    };
    let path = dir.join(format!(
        "{stem}.{}",
        ashlar_people::cooked::PERSON_EXTENSION
    ));
    fs::write(&path, recipe.to_bytes()?).with_context(|| format!("writing {}", path.display()))?;
    println!("  wearing {} in {}", worn.join(", "), path.display());
    println!(
        "  {} maps in files of their own, {} of them new",
        shared.0, shared.1
    );
    Ok(())
}

/// A map smaller than this stays in the file that draws with it: a file of its own
/// would cost more to open than it saves.
const SHARED_MAP_BYTES: usize = 64 * 1024;

/// Takes the larger maps out of `drawn` and writes each into `dir` under the name of its
/// content, where no file of that name is there yet: the people of one pack then hold
/// its maps once. Returns how many maps were taken out and how many files were written.
fn share_maps(
    drawn: &mut ashlar_people::cooked::CookedDrawn,
    dir: &Path,
) -> Result<(usize, usize)> {
    let taken = drawn.share_maps(SHARED_MAP_BYTES);
    let mut written = 0;
    for (name, map) in &taken {
        let path = dir.join(name);
        if path.exists() {
            continue;
        }
        fs::write(&path, map.to_map_bytes()?)
            .with_context(|| format!("writing {}", path.display()))?;
        written += 1;
    }
    Ok((taken.len(), written))
}

/// What `cook-cast` is asked for.
#[derive(clap::Args)]
struct CastAsk {
    /// The `.bodypack` to cook.
    #[arg(long)]
    pack: PathBuf,
    /// The roles, a RON `RoleTable`. Use with --person to draw a new cast.
    #[arg(long, required_unless_present = "recipe", conflicts_with = "recipe")]
    roles: Option<PathBuf>,
    /// A saved JSON recipe with each person's choices, in place of --roles and --person.
    #[arg(long, conflicts_with = "people")]
    recipe: Option<PathBuf>,
    /// Save all the choices to a new JSON file to edit or reuse with --recipe.
    #[arg(long)]
    record: Option<PathBuf>,
    /// Draw or validate the recipe without cooking any meshes. Requires --record.
    #[arg(long, requires = "record")]
    record_only: bool,
    /// A person, as `NAME=ROLE:SEED`. Given more than once for more people.
    #[arg(long = "person")]
    people: Vec<String>,
    /// A file of clips, as for `cook-character`. Every person is cooked with them.
    #[arg(long = "clip")]
    clips: Vec<PathBuf>,
    /// The name of a clip that loops. Given more than once for more clips.
    #[arg(long = "loop")]
    looped: Vec<String>,
    /// How much of each is cooked, as for `cook-character`.
    #[arg(long, value_enum, default_value_t = CookDetail::Street)]
    detail: CookDetail,
    /// Cut the skin beneath short sleeves as a separate, removable piece.
    #[arg(long)]
    sleeve_roots: bool,
    /// Generate leg-driven shape corrections on short tunic skirts.
    #[arg(long)]
    moving_hems: bool,
    /// The directory the people are written to.
    #[arg(short, long)]
    out: PathBuf,
}

/// A colour as a screen shows it, `#rrggbb`, for a linear one.
fn shown(colour: [f32; 3]) -> String {
    let [r, g, b] = colour.map(|c| {
        let c = c.clamp(0.0, 1.0);
        let c = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a channel from nought to one"
        )]
        let byte = (c * 255.0).round() as u8;
        byte
    });
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Cooks every person `ask` names, cast on its pack from its table of roles.
fn cook_cast(ask: &CastAsk) -> Result<()> {
    use ashlar_people_bake::PeopleWorkshop;
    let bytes = fs::read(&ask.pack).with_context(|| format!("reading {}", ask.pack.display()))?;
    let body_pack = decode_body_pack(&bytes)?;
    let recipe = recipe::resolve(ask, &body_pack)?;
    if ask.record_only {
        return recipe.save(ask.record.as_deref().context("supply --record")?);
    }
    if recipe
        .people
        .iter()
        .any(|p| p.cast.wardrobe != ashlar_people_wardrobe::WardrobeSpec::nothing())
    {
        body_pack
            .needs(ashlar_people::PackAbility::Measures)
            .map_err(|why| {
                anyhow::anyhow!(
                    "check the base's bone roles and skin regions before cutting clothes: {why}"
                )
            })?;
    }
    let imported = read_clips(&ask.clips, &ask.looped)?;
    let workshop = PeopleWorkshop::new(body_pack, ask.detail.detail())
        .with_sleeve_roots(ask.sleeve_roots)
        .with_moving_hems(ask.moving_hems);
    fs::create_dir_all(&ask.out).with_context(|| format!("making {}", ask.out.display()))?;
    if let Some(path) = &ask.record {
        recipe.save(path)?;
    }
    for recipe::Named { name, cast } in &recipe.people {
        println!(
            "{name}: `{}` from seed {}",
            cast.role.as_str(),
            cast.spec.seed
        );
        for (slider, value) in &cast.spec.sliders {
            println!("  {slider} {value:+.2}");
        }
        for (shape, held) in &cast.spec.sculpt_overrides {
            println!("  {shape} held at {held:+.2}");
        }
        let person = &cast.spec.phenotype;
        println!(
            "  {:.0} years, {:.2} m, weight {:+.2}, muscle {:+.2}",
            person.age, person.height_m, person.weight, person.muscle
        );
        for (dye, colour) in &workshop.pack().dyes_of(&cast.spec) {
            println!("  {dye} {}", shown(*colour));
        }
        let worn: Vec<&str> = cast.wears.iter().map(String::as_str).collect();
        let out = ask
            .out
            .join(format!("{name}.{}", ashlar_people::cooked::BODY_EXTENSION));
        write_person(
            &workshop,
            &PersonAsk {
                spec: &cast.spec,
                head: None,
                hair: cast.hair,
                worn: &worn,
                parts: &worn,
                garb: (cast.wardrobe != ashlar_people_wardrobe::WardrobeSpec::nothing())
                    .then_some(&cast.wardrobe),
            },
            &imported,
            &out,
        )?;
    }
    Ok(())
}

/// Says what the cooked body in `bytes` holds: what was cooked is what a game draws, so
/// this is where to look when a person on screen lacks something their source has.
/// Says what of a cooked body hangs loose: each sway, the bone it hangs from and how
/// many parts it moves.
fn print_sways(body: &ashlar_people::cooked::CookedBody) {
    let drawn = &body.drawn;
    for sway in &drawn.sways {
        let moved = drawn
            .parts
            .iter()
            .filter(|part| {
                drawn.meshes[part.mesh as usize].morphs.iter().any(|morph| {
                    ashlar_people::cooked::sway_of_shape(&morph.name)
                        .is_some_and(|(name, ..)| name == sway.name)
                })
            })
            .count();
        println!(
            "sway {:10} hangs from `{}`, resting at {:?} in its frame: {} parts, {} swings a \
             second, damping {}, reach {} m",
            sway.name,
            body.bones[usize::from(sway.bone)].name,
            sway.rest,
            moved,
            sway.rate,
            sway.damping,
            sway.reach
        );
    }
}

fn inspect_body(bytes: &[u8], list: bool) -> Result<()> {
    use ashlar_people::cooked::CookedBody;
    let body = CookedBody::from_bytes(bytes)?;
    let drawn = &body.drawn;
    println!("Size:       {} bytes", bytes.len());
    println!("Bones:      {}", body.bones.len());
    println!("Sockets:    {}", body.sockets.len());
    println!("Distant:    {} pieces", body.distant.len());
    println!(
        "Parts:      {} ({} meshes, {} materials, {} maps)",
        drawn.parts.len(),
        drawn.meshes.len(),
        drawn.materials.len(),
        drawn.images.len()
    );
    print_sways(&body);
    for part in &drawn.parts {
        let mesh = &drawn.meshes[part.mesh as usize];
        let material = &drawn.materials[part.material as usize];
        let base = &material.base;
        let kind = format!("{:?}", material.kind);
        let kind = kind.split([' ', '{']).next().unwrap_or_default();
        let map = |slot: Option<u32>| slot.map_or_else(|| "-".to_owned(), |at| at.to_string());
        println!(
            "part {:28} {:?}: {} vertices, {} triangles, {} shapes{}{}{}; {kind} {:?}{}{}, \
             maps colour {} normal {} rough {} occlusion {}, uv {:?}",
            part.name,
            part.role,
            mesh.positions.len(),
            mesh.indices.len() / 3,
            mesh.morphs.len(),
            if mesh.colors.is_empty() {
                ""
            } else {
                ", colours"
            },
            if mesh.tangents.is_empty() {
                ""
            } else {
                ", tangents"
            },
            if mesh.joint_indices.is_empty() {
                ", rigid"
            } else {
                ""
            },
            base.alpha,
            if base.double_sided { " two-sided" } else { "" },
            if part.casts_shadows { "" } else { " no shadow" },
            map(base.base_color_texture),
            map(base.normal_map_texture),
            map(base.metallic_roughness_texture),
            map(base.occlusion_texture),
            base.uv_transform,
        );
        if list {
            for morph in &mesh.morphs {
                println!("  shape {}", morph.name);
            }
        }
    }
    for (at, image) in drawn.images.iter().enumerate() {
        println!(
            "map {at}: {}x{} {:?}{}, {} levels, {}",
            image.width,
            image.height,
            image.encoding,
            if image.srgb { " sRGB" } else { "" },
            image.mip_levels,
            image.shared.as_ref().map_or_else(
                || format!("{} bytes", image.data.len()),
                |name| format!("in {name}, {} bytes", image.expected_bytes())
            )
        );
    }
    for clip in &body.clips {
        println!(
            "clip {:16} {} poses, {:.2} s{}, {:.2} m/s, shapes {:?}",
            clip.name,
            clip.pelvis_offsets.len(),
            clip.duration,
            if clip.looped { ", looped" } else { "" },
            clip.speed,
            clip.shapes
                .iter()
                .map(|track| track.name.as_str())
                .collect::<Vec<_>>()
        );
    }
    if list {
        for bone in &body.bones {
            println!("bone {} {:?}", bone.name, bone.role);
        }
        list_sockets(&body);
    }
    Ok(())
}

/// Prints where each socket of a cooked body rests, in metres from between its feet, the
/// bone it hangs from and how far from that bone it is.
fn list_sockets(body: &ashlar_people::cooked::CookedBody) {
    for socket in &body.sockets {
        let bone = usize::from(socket.bone);
        let rest = body
            .inverse_bindposes
            .get(bone)
            .map_or(glam::Mat4::IDENTITY, |inverse| {
                glam::Mat4::from_cols_array(inverse).inverse()
            });
        let from = Vec3::from_array(socket.translation);
        let at = rest.transform_point3(from);
        println!(
            "socket {} at [{:.3}, {:.3}, {:.3}], {:.3} m from `{}`",
            socket.name,
            at.x,
            at.y,
            at.z,
            from.length(),
            body.bones.get(bone).map_or("?", |bone| bone.name.as_str()),
        );
    }
}

/// Prints where each bone of a cooked body is in the poses asked for, and from the
/// second pose on how far it has moved from the first. With `held`, the feet that are down
/// are held as a game holds them, and each bone that moves or turns for it is listed.
fn inspect_poses(bytes: &[u8], asked: &[String], held: bool) -> Result<()> {
    use ashlar_people::cooked::CookedBody;
    use ashlar_people_anim::{Contacts, FootLock, MotionBank, Pose, Rig};
    let body = CookedBody::from_bytes(bytes)?;
    let rig = Rig::from_cooked(&body.bones).context("the body's bones make no rig")?;
    let bank = MotionBank::from_cooked_clips(&body.clips);
    let mut lock = FootLock::default();
    let mut first: Option<Vec<glam::Vec3>> = None;
    for pose in asked {
        let (name, seconds) = pose
            .split_once('@')
            .with_context(|| format!("{pose}: a pose is written CLIP@SECONDS"))?;
        let seconds: f32 = seconds
            .parse()
            .with_context(|| format!("{pose}: {seconds} is not a time in seconds"))?;
        let Some(clip) = bank.get(name) else {
            let holds: Vec<&str> = body.clips.iter().map(|clip| clip.name.as_str()).collect();
            anyhow::bail!("the body has no clip {name}; it holds {holds:?}");
        };
        let mut made = Pose::bind(&rig);
        clip.sample_into(seconds, &mut made);
        let places = |pose: &Pose| -> Vec<glam::Vec3> {
            (0..body.bones.len())
                .map(|bone| pose.position(&rig, bone))
                .collect()
        };
        let at = places(&made);
        println!("{name} at {seconds} s");
        if held {
            let down = Contacts::of_compressed(&rig, clip).at(seconds);
            let mut stood = made.clone();
            lock.hold(&rig, &mut stood, (glam::Vec3::ZERO, 0.0), down, 1.0 / 60.0);
            println!("  feet down {down:?}");
            for (index, (bone, was)) in body.bones.iter().zip(&at).enumerate() {
                let now = stood.position(&rig, index);
                let turned = stood
                    .world(&rig, index)
                    .angle_between(made.world(&rig, index))
                    .to_degrees();
                let moved = (now - *was) * 1000.0;
                if moved.length() > 0.05 || turned > 0.05 {
                    println!(
                        "  {:28} held {:7.1} {:7.1} {:7.1} mm, turned {turned:5.1} deg",
                        bone.name, moved.x, moved.y, moved.z
                    );
                }
            }
            continue;
        }
        for (index, (bone, here)) in body.bones.iter().zip(&at).enumerate() {
            let moved = first.as_ref().map_or_else(String::new, |first| {
                let from = (*here - first[index]) * 1000.0;
                format!("  moved {:7.1} {:7.1} {:7.1} mm", from.x, from.y, from.z)
            });
            println!(
                "  {:28} {:8.4} {:8.4} {:8.4}{moved}",
                bone.name, here.x, here.y, here.z
            );
        }
        first.get_or_insert(at);
    }
    Ok(())
}

#[derive(Deserialize)]
struct RigBoneJson {
    parent: String,
    head: RigEndpointJson,
    tail: RigEndpointJson,
}

#[derive(Deserialize)]
struct RigEndpointJson {
    strategy: String,
    #[serde(default)]
    cube_name: Option<String>,
    #[serde(default)]
    vertex_indices: Vec<u32>,
}

#[derive(Deserialize)]
struct WeightsFileJson {
    weights: BTreeMap<String, Vec<(u32, f32)>>,
}

/// Prints what a body pack holds, and with `list` each morph, slider and landmark.
fn inspect_pack(bytes: &[u8], list: bool) -> Result<()> {
    let pack = decode_body_pack(bytes)?;
    println!("Pack:       {}", pack.name);
    println!("License:    {}", pack.license);
    println!("Size:       {} bytes (compressed)", bytes.len());
    println!("Vertices:   {}", pack.mesh.positions.len());
    println!("UV Pool:    {}", pack.mesh.uv_pool.len());
    println!("Body Quads: {}", pack.mesh.quads.len());
    println!("Regions:    {}", pack.regions.len());
    println!("Morphs:     {}", pack.morphs.len());
    println!("Sliders:    {}", pack.sliders.len());
    println!("Bones:      {}", pack.bones.len());
    println!("Sockets:    {}", pack.sockets.len());
    println!("Colliders:  {}", pack.colliders.len());
    println!("Landmarks:  {}", pack.landmarks.len());
    println!("Has Eyes:   {}", pack.eyes.is_some());
    println!("Aux Meshes: {}", pack.aux_submeshes.len());
    for part in &pack.parts {
        println!(
            "part {:20} worn in `{}` over layer {}: {} meshes",
            part.name,
            part.slot,
            part.layer,
            part.meshes.len()
        );
    }
    // The colour each material is on average where it is first drawn: on the body, or
    // on the first part that has it.
    let mut made = pack.made_colors(None);
    for part in &pack.parts {
        for (made, on_part) in made.iter_mut().zip(pack.made_colors(Some(part))) {
            *made = made.or(on_part);
        }
    }
    for (material, made) in pack.materials.iter().zip(made) {
        let drawn = if material.skin {
            "skin"
        } else if material.hair {
            "hair"
        } else {
            "standard"
        };
        let made = made.map_or_else(
            || "not drawn".to_owned(),
            |[red, green, blue]| {
                let byte = |channel: f32| {
                    let channel = channel.clamp(0.0, 1.0);
                    let written = if channel <= 0.003_130_8 {
                        channel * 12.92
                    } else {
                        1.055 * channel.powf(1.0 / 2.4) - 0.055
                    };
                    (written * 255.0).round() as u8
                };
                format!(
                    "#{:02x}{:02x}{:02x} on average",
                    byte(red),
                    byte(green),
                    byte(blue)
                )
            },
        );
        println!("material {:16} drawn as {drawn:8} {made}", material.name);
    }
    for dye in &pack.dyes {
        println!("dye {:21} colours {}", dye.name, dye.materials.join(", "));
    }
    for slider in &pack.sliders {
        println!(
            "slider {:18} from {} to {}, {} when not given",
            slider.name, slider.min, slider.max, slider.default
        );
    }
    if list {
        for morph in &pack.morphs {
            println!("morph {:?} {}", morph.category, morph.name);
        }
        for slider in &pack.sliders {
            println!(
                "slider {} {}..{} {:?}",
                slider.name, slider.min, slider.max, slider.rule
            );
        }
        for name in pack.landmarks.keys() {
            println!("landmark {name}");
        }
    }
    Ok(())
}

fn pack_gltf(
    glb: &Path,
    manifest: Option<&Path>,
    grooms: Option<&Path>,
    out: &Path,
    hero_rig: bool,
) -> Result<()> {
    let library = if let Some(path) = grooms {
        let text = fs::read_to_string(path)
            .with_context(|| format!("reading hair catalogue {}", path.display()))?;
        Some(
            ron::from_str(&text)
                .with_context(|| format!("parsing hair catalogue {}", path.display()))?,
        )
    } else {
        None
    };
    let pack = gltf_pack::compile_with_grooms(glb, manifest, hero_rig, library.as_ref())?;
    write_pack(&pack, out)?;
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Review(args) => review::run(args)?,
        Command::PackSynthetic { out } => {
            let pack = build_synthetic_pack();
            write_pack(&pack, &out)?;
        }
        Command::PackAnny {
            anny_dir,
            out,
            hero_rig,
        } => {
            let mut pack = compile_anny(&anny_dir)?;
            if hero_rig {
                ensure_hero_rig(&mut pack);
            }
            write_pack(&pack, &out)?;
        }
        Command::PackGltf {
            glb,
            manifest,
            grooms,
            out,
            hero_rig,
        } => pack_gltf(&glb, manifest.as_deref(), grooms.as_deref(), &out, hero_rig)?,
        Command::CookCharacter {
            pack,
            clips,
            looped,
            height,
            detail,
            wears,
            garbs,
            spec,
            head_spec,
            sliders,
            dyes,
            out,
        } => cook_character(&CookAsk {
            pack: &pack,
            clips: &clips,
            looped: &looped,
            height,
            detail,
            wears: &wears,
            garbs: &garbs,
            spec: spec.as_deref(),
            head_spec: head_spec.as_deref(),
            sliders: &sliders,
            dyes: &dyes,
            out: &out,
        })?,
        Command::CookCast(ask) => cook_cast(&ask)?,
        Command::ScanFit(ask) => fit::scan(&ask)?,
        Command::UpgradePack {
            input,
            out,
            hero_rig,
        } => {
            let bytes = fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
            let mut pack = decode_body_pack(&bytes)?;
            if hero_rig {
                ensure_hero_rig(&mut pack);
            }
            write_pack(&pack, &out)?;
        }
        Command::Inspect {
            path,
            list,
            pose,
            held,
        } => {
            let bytes = fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            if path.extension().and_then(|e| e.to_str()) == Some("body") {
                if pose.is_empty() {
                    return inspect_body(&bytes, list);
                }
                return inspect_poses(&bytes, &pose, held);
            }
            inspect_pack(&bytes, list)?;
        }
        Command::Textures {
            character,
            out_dir,
            pack,
            size,
        } => dump_textures(&character, &out_dir, &pack, size)?,
        Command::Lookdev {
            pack,
            out_dir,
            outfits_only,
        } => {
            run_lookdev(&pack, &out_dir, outfits_only)?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn run_lookdev(pack: &Path, out_dir: &Path, outfits_only: bool) -> Result<()> {
    let bytes = fs::read(pack).with_context(|| format!("reading {}", pack.display()))?;
    let body_pack = decode_body_pack(&bytes)?;
    let cache = ashlar_people_skin::CanonicalSkinCache::build(&body_pack.mesh, 2048);

    // 1. Rugged mercenary archetype
    let mut mercenary = ashlar_people::CharacterSpec {
        seed: 42,
        ..Default::default()
    };
    mercenary.phenotype.height_m = 1.84;
    mercenary.phenotype.age = 44.0;
    mercenary.phenotype.sex = -0.85;
    mercenary.phenotype.muscle = 0.65;
    mercenary.phenotype.weight = 0.10;
    mercenary.phenotype.ancestry = [0.78, 0.08, 0.14];
    mercenary.phenotype.asymmetry = 0.30;
    // Broad, weathered face: heavy jaw, a nose broken once, narrow pale eyes.
    mercenary.face.face_width = 0.25;
    mercenary.face.jaw_width = 0.60;
    mercenary.face.chin_width = 0.35;
    mercenary.face.chin_prominence = 0.40;
    mercenary.face.cheekbones = 0.35;
    mercenary.face.cheek_fullness = -0.20;
    mercenary.face.brow_ridge = 0.30;
    mercenary.face.nose_bridge = 0.55;
    mercenary.face.nose_width = 0.25;
    mercenary.face.nose_length = 0.15;
    mercenary.face.eye_size = -0.25;
    mercenary.face.eye_tilt = -0.15;
    mercenary.face.lip_fullness = -0.30;
    mercenary.face.mouth_width = 0.20;
    mercenary.appearance.melanin = 0.38;
    mercenary.appearance.hemoglobin = 0.50;
    mercenary.appearance.skin_roughness = 0.64;
    mercenary.appearance.freckles = 0.30;
    mercenary.appearance.beard = ashlar_people::BeardStyle::ShortBeard;
    mercenary.appearance.hair_color = [0.11, 0.08, 0.06];
    mercenary.appearance.eye_color = [0.26, 0.29, 0.3];
    mercenary
        .sculpt_overrides
        .insert("eyeBlinkLeft".into(), 0.036);
    mercenary
        .sculpt_overrides
        .insert("eyeBlinkRight".into(), 0.036);
    mercenary
        .sculpt_overrides
        .insert("eyeSquintLeft".into(), 0.13);
    mercenary
        .sculpt_overrides
        .insert("eyeSquintRight".into(), 0.13);
    mercenary
        .sculpt_overrides
        .insert("browDownLeft".into(), 0.07);
    mercenary
        .sculpt_overrides
        .insert("browDownRight".into(), 0.07);

    // 2. Refined scholar archetype
    let mut scholar = ashlar_people::CharacterSpec {
        seed: 108,
        ..Default::default()
    };
    scholar.phenotype.height_m = 1.80;
    scholar.phenotype.age = 39.0;
    scholar.phenotype.sex = -0.75;
    scholar.phenotype.muscle = 0.20;
    scholar.phenotype.weight = -0.05;
    scholar.phenotype.ancestry = [0.85, 0.05, 0.10];
    scholar.phenotype.asymmetry = 0.12;
    // Long, narrow scholar's face: high forehead, long nose, hollow cheeks, an easy half-smile.
    scholar.face.face_width = -0.30;
    scholar.face.jaw_width = 0.05;
    scholar.face.chin_width = -0.15;
    scholar.face.chin_height = 0.30;
    scholar.face.chin_prominence = 0.15;
    scholar.face.cheekbones = 0.30;
    scholar.face.cheek_fullness = -0.30;
    scholar.face.brow_ridge = 0.05;
    scholar.face.nose_length = 0.50;
    scholar.face.nose_bridge = 0.25;
    scholar.face.nose_width = -0.20;
    scholar.face.eye_size = 0.15;
    scholar.face.eye_tilt = -0.05;
    scholar.face.mouth_width = 0.10;
    scholar.appearance.melanin = 0.20;
    scholar.appearance.hemoglobin = 0.40;
    scholar.appearance.skin_roughness = 0.44;
    scholar.appearance.freckles = 0.05;
    scholar.appearance.beard = ashlar_people::BeardStyle::HeavyStubble;
    scholar.appearance.hair_color = [0.24, 0.13, 0.06];
    scholar.appearance.eye_color = [0.32, 0.2, 0.09];
    scholar
        .sculpt_overrides
        .insert("eyeBlinkLeft".into(), 0.033);
    scholar
        .sculpt_overrides
        .insert("eyeBlinkRight".into(), 0.033);
    scholar
        .sculpt_overrides
        .insert("eyeSquintLeft".into(), 0.09);
    scholar
        .sculpt_overrides
        .insert("eyeSquintRight".into(), 0.09);
    scholar
        .sculpt_overrides
        .insert("mouthSmileLeft".into(), 0.14);
    scholar
        .sculpt_overrides
        .insert("mouthSmileRight".into(), 0.09);

    // 3. Sharp-featured cleric archetype
    let mut cleric = ashlar_people::CharacterSpec {
        seed: 256,
        ..Default::default()
    };
    cleric.phenotype.height_m = 1.69;
    cleric.phenotype.age = 28.0;
    cleric.phenotype.sex = 0.90;
    cleric.phenotype.muscle = 0.18;
    cleric.phenotype.weight = -0.15;
    cleric.phenotype.ancestry = [0.82, 0.04, 0.14];
    cleric.phenotype.asymmetry = 0.10;
    // Sharp, pale face: high cheekbones over hollow cheeks, pointed chin, upturned eyes.
    cleric.face.face_width = -0.30;
    cleric.face.jaw_width = -0.35;
    cleric.face.chin_width = -0.50;
    cleric.face.chin_height = 0.15;
    cleric.face.chin_prominence = 0.25;
    cleric.face.cheekbones = 0.70;
    cleric.face.cheek_height = 0.40;
    cleric.face.cheek_fullness = -0.30;
    cleric.face.brow_ridge = -0.10;
    cleric.face.nose_width = -0.40;
    cleric.face.nose_bridge = 0.15;
    cleric.face.nose_length = 0.10;
    cleric.face.eye_size = 0.20;
    cleric.face.eye_tilt = 0.45;
    cleric.face.lip_fullness = 0.30;
    cleric.face.cupids_bow = 0.50;
    cleric.appearance.melanin = 0.12;
    cleric.appearance.hemoglobin = 0.30;
    cleric.appearance.skin_roughness = 0.40;
    cleric.appearance.freckles = 0.02;
    cleric.appearance.beard = ashlar_people::BeardStyle::CleanShaven;
    cleric.appearance.hair_color = [0.06, 0.055, 0.055];
    cleric.appearance.eye_color = [0.24, 0.34, 0.3];
    cleric.sculpt_overrides.insert("eyeBlinkLeft".into(), 0.036);
    cleric
        .sculpt_overrides
        .insert("eyeBlinkRight".into(), 0.036);
    cleric.sculpt_overrides.insert("eyeSquintLeft".into(), 0.06);
    cleric
        .sculpt_overrides
        .insert("eyeSquintRight".into(), 0.06);

    if !outfits_only {
        lookdev::render_lookdev_portrait(
            &body_pack,
            &cache,
            &mercenary,
            ashlar_people_skin::HairStyle::ShortCrop,
            0.28,
            &out_dir.join("lookdev_mercenary.png"),
        )?;
        lookdev::render_lookdev_portrait(
            &body_pack,
            &cache,
            &scholar,
            ashlar_people_skin::HairStyle::CenterPart,
            -0.24,
            &out_dir.join("lookdev_scholar.png"),
        )?;
        lookdev::render_lookdev_portrait(
            &body_pack,
            &cache,
            &cleric,
            ashlar_people_skin::HairStyle::LongWaves,
            0.22,
            &out_dir.join("lookdev_cleric.png"),
        )?;
        lookdev::render_lookdev_portrait(
            &body_pack,
            &cache,
            &scholar,
            ashlar_people_skin::HairStyle::CenterPart,
            -0.92,
            &out_dir.join("lookdev_scholar_profile.png"),
        )?;
        lookdev::render_lookdev_portrait(
            &body_pack,
            &cache,
            &cleric,
            ashlar_people_skin::HairStyle::LongWaves,
            0.82,
            &out_dir.join("lookdev_cleric_profile.png"),
        )?;
        lookdev::render_lookdev_portrait(
            &body_pack,
            &cache,
            &scholar,
            ashlar_people_skin::HairStyle::CenterPart,
            0.34,
            &out_dir.join("lookdev_shortcrop.png"),
        )?;
    }

    // Full-body, bust, back, and LIVE ANIMATED Idle / Walk look-dev showcases!
    let breeze = Vec3::new(1.2, 0.0, -2.4);
    lookdev::render_lookdev_wardrobe(
        &body_pack,
        &cache,
        &mercenary,
        &ashlar_people_wardrobe::OutfitPreset::Ranger.build(),
        ashlar_people_skin::HairStyle::SweptMedium,
        lookdev::LookdevFraming::FullBody,
        lookdev::LookdevPose::Idle,
        0.34,
        breeze,
        &out_dir.join("lookdev_outfit_ranger.png"),
    )?;
    lookdev::render_lookdev_wardrobe(
        &body_pack,
        &cache,
        &mercenary,
        &ashlar_people_wardrobe::OutfitPreset::Ranger.build(),
        ashlar_people_skin::HairStyle::SweptMedium,
        lookdev::LookdevFraming::FullBody,
        lookdev::LookdevPose::Idle,
        2.55,
        breeze,
        &out_dir.join("lookdev_outfit_ranger_back.png"),
    )?;
    lookdev::render_lookdev_wardrobe(
        &body_pack,
        &cache,
        &cleric,
        &ashlar_people_wardrobe::OutfitPreset::Paladin.build(),
        ashlar_people_skin::HairStyle::LongWaves,
        lookdev::LookdevFraming::FullBody,
        lookdev::LookdevPose::WalkStride,
        0.40,
        breeze,
        &out_dir.join("lookdev_outfit_paladin.png"),
    )?;
    lookdev::render_lookdev_wardrobe(
        &body_pack,
        &cache,
        &cleric,
        &ashlar_people_wardrobe::OutfitPreset::Paladin.build(),
        ashlar_people_skin::HairStyle::LongWaves,
        lookdev::LookdevFraming::Bust,
        lookdev::LookdevPose::Idle,
        0.34,
        breeze,
        &out_dir.join("lookdev_outfit_paladin_bust.png"),
    )?;
    lookdev::render_lookdev_wardrobe(
        &body_pack,
        &cache,
        &scholar,
        &ashlar_people_wardrobe::OutfitPreset::Scholar.build(),
        ashlar_people_skin::HairStyle::SweptMedium,
        lookdev::LookdevFraming::FullBody,
        lookdev::LookdevPose::WalkStride,
        -0.34,
        breeze,
        &out_dir.join("lookdev_outfit_scholar.png"),
    )?;
    println!(
        "Rendered look-dev images to {}/lookdev_*.png",
        out_dir.display()
    );
    Ok(())
}

fn write_pack(pack: &BodyPack, out: &Path) -> Result<()> {
    let bytes = encode_body_pack(pack, true)?;
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, &bytes).with_context(|| format!("writing {}", out.display()))?;
    println!(
        "Wrote {} ({:.2} MB, {} verts, {} body quads, {} morphs, {} bones, {} sockets)",
        out.display(),
        (bytes.len() as f64) / (1024.0 * 1024.0),
        pack.mesh.positions.len(),
        pack.mesh.quads.len(),
        pack.morphs.len(),
        pack.bones.len(),
        pack.sockets.len(),
    );
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn compile_anny(anny_dir: &Path) -> Result<BodyPack> {
    let data_dir = anny_dir.join("src/anny/data");
    let mpfb = data_dir.join("mpfb2");
    let base_obj_path = mpfb.join("3dobjs/base.obj");
    let rig_path = mpfb.join("rigs/standard/rig.game_engine.json");
    let weights_path = mpfb.join("rigs/standard/weights.game_engine.json");

    // 1. Parse base.obj with group tracking and native split-seam face-varying UVs.
    let obj_text = fs::read_to_string(&base_obj_path)
        .with_context(|| format!("reading {}", base_obj_path.display()))?;
    let mut positions = Vec::new();
    let mut raw_uvs = Vec::new();
    let mut vert_uvs: Vec<Option<Vec2>> = Vec::new();
    let mut group_quads: HashMap<String, Vec<[u32; 4]>> = HashMap::new();
    let mut group_face_uvs: HashMap<String, Vec<[u32; 4]>> = HashMap::new();
    let mut group_verts: HashMap<String, BTreeSet<u32>> = HashMap::new();
    let mut current_group = String::from("default");

    for line in obj_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        match parts.next() {
            Some("v") => {
                let x: f32 = parts.next().context("v.x")?.parse()?;
                let y: f32 = parts.next().context("v.y")?.parse()?;
                let z: f32 = parts.next().context("v.z")?.parse()?;
                // MakeHuman hm08 units are decimetres (~17 units tall) -> metres.
                positions.push(Vec3::new(x, y, z) * 0.1);
                vert_uvs.push(None);
            }
            Some("vt") => {
                let u: f32 = parts.next().context("vt.u")?.parse()?;
                let v: f32 = parts.next().context("vt.v")?.parse()?;
                raw_uvs.push(Vec2::new(u, 1.0 - v));
            }
            Some("g") => {
                parts
                    .next()
                    .unwrap_or("default")
                    .clone_into(&mut current_group);
            }
            Some("f") => {
                let verts: Vec<(u32, Option<u32>)> = parts
                    .map(parse_obj_face_corner)
                    .collect::<Result<Vec<_>>>()?;
                if verts.len() < 3 {
                    continue;
                }
                let g_verts = group_verts.entry(current_group.clone()).or_default();
                for &(vi, ti) in &verts {
                    g_verts.insert(vi);
                    if let (Some(slot), Some(t_idx)) = (vert_uvs.get_mut(vi as usize), ti)
                        && slot.is_none()
                    {
                        *slot = raw_uvs.get(t_idx as usize).copied();
                    }
                }
                let uv_of = |ti: Option<u32>| ti.unwrap_or(0);
                let g_quads = group_quads.entry(current_group.clone()).or_default();
                let g_fuvs = group_face_uvs.entry(current_group.clone()).or_default();
                if verts.len() == 3 {
                    g_quads.push([verts[0].0, verts[1].0, verts[2].0, verts[2].0]);
                    g_fuvs.push([
                        uv_of(verts[0].1),
                        uv_of(verts[1].1),
                        uv_of(verts[2].1),
                        uv_of(verts[2].1),
                    ]);
                } else if verts.len() == 4 {
                    g_quads.push([verts[0].0, verts[1].0, verts[2].0, verts[3].0]);
                    g_fuvs.push([
                        uv_of(verts[0].1),
                        uv_of(verts[1].1),
                        uv_of(verts[2].1),
                        uv_of(verts[3].1),
                    ]);
                } else {
                    for i in 1..(verts.len() - 1) {
                        g_quads.push([verts[0].0, verts[i].0, verts[i + 1].0, verts[i + 1].0]);
                        g_fuvs.push([
                            uv_of(verts[0].1),
                            uv_of(verts[i].1),
                            uv_of(verts[i + 1].1),
                            uv_of(verts[i + 1].1),
                        ]);
                    }
                }
            }
            _ => {}
        }
    }

    let body_quads = group_quads
        .get("body")
        .cloned()
        .context("base.obj missing 'g body'")?;
    let body_face_uvs = group_face_uvs.get("body").cloned().unwrap_or_default();
    if positions.is_empty() || body_quads.is_empty() {
        bail!("base.obj contained no body geometry");
    }
    if raw_uvs.is_empty() {
        raw_uvs.push(Vec2::ZERO);
    }
    let v_count = positions.len();
    let uvs: Vec<Vec2> = vert_uvs
        .into_iter()
        .map(|u| u.unwrap_or(Vec2::ZERO))
        .collect();

    // 2. Parse rig.game_engine.json and topologically sort all 53 bones.
    let rig_map: BTreeMap<String, RigBoneJson> =
        serde_json::from_str(&fs::read_to_string(&rig_path)?)?;
    let ordered_names = topo_sort_bones(&rig_map)?;
    let name_to_idx: HashMap<String, u16> = ordered_names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.clone(), i as u16))
        .collect();

    let mut bones = Vec::with_capacity(ordered_names.len());
    for name in &ordered_names {
        let def = &rig_map[name];
        let parent = if def.parent.is_empty() {
            None
        } else {
            name_to_idx.get(&def.parent).copied()
        };
        let head = endpoint_to_landmark(&def.head, &group_verts)?;
        let tail = endpoint_to_landmark(&def.tail, &group_verts)?;
        bones.push(BoneTemplate {
            name: name.clone(),
            role: infer_bone_role(name),
            parent,
            head,
            tail,
            world_bind_rotation: Quat::IDENTITY,
            twist: None,
        });
    }

    // 3. Parse weights.game_engine.json -> top-4 normalized skin weights per vertex.
    let weights_file: WeightsFileJson = serde_json::from_str(&fs::read_to_string(&weights_path)?)?;
    let mut per_vert: Vec<Vec<(u16, f32)>> = vec![Vec::new(); v_count];
    for (bone_name, pairs) in &weights_file.weights {
        let Some(&b_idx) = name_to_idx.get(bone_name) else {
            continue;
        };
        for &(vi, w) in pairs {
            if (vi as usize) < v_count && w > 1e-5 {
                per_vert[vi as usize].push((b_idx, w));
            }
        }
    }
    let pelvis_idx = name_to_idx.get("pelvis").copied().unwrap_or(0);
    let mut joint_indices = vec![[pelvis_idx, 0, 0, 0]; v_count];
    let mut joint_weights = vec![[1.0_f32, 0.0, 0.0, 0.0]; v_count];
    for (vi, entries) in per_vert.iter_mut().enumerate() {
        if entries.is_empty() {
            continue;
        }
        entries.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut ji = [0u16; 4];
        let mut jw = [0.0_f32; 4];
        for (slot, &(b, w)) in entries.iter().take(4).enumerate() {
            ji[slot] = b;
            jw[slot] = w;
        }
        joint_indices[vi] = ji;
        joint_weights[vi] = normalize_weights(jw);
    }

    // 4. Auto-classify all 13,378 body quads into accurate 24-zone BodyRegions.
    let head_center = group_centroid(&group_verts, "joint-head", &positions);
    let eye_center = group_centroid(&group_verts, "helper-l-eye", &positions);
    let face_regions: Vec<BodyRegion> = body_quads
        .iter()
        .map(|q| {
            classify_body_quad(
                *q,
                &positions,
                &joint_indices,
                &ordered_names,
                head_center,
                eye_center.y,
            )
        })
        .collect();

    // 5. Eyes + Mouth Interior (Teeth & Tongue).
    let head_bone = name_to_idx.get("head").copied().unwrap_or(0);
    let eyes = match (
        group_verts.get("helper-l-eye"),
        group_verts.get("helper-r-eye"),
    ) {
        (Some(lv), Some(rv)) => Some([
            EyeTemplate {
                bone: head_bone,
                vertices: lv.iter().copied().collect(),
            },
            EyeTemplate {
                bone: head_bone,
                vertices: rv.iter().copied().collect(),
            },
        ]),
        _ => None,
    };

    let mut aux_submeshes = Vec::new();
    let mut teeth_quads = Vec::new();
    let mut teeth_face_uvs = Vec::new();
    if let Some(q) = group_quads.get("helper-upper-teeth") {
        teeth_quads.extend_from_slice(q);
        if let Some(u) = group_face_uvs.get("helper-upper-teeth") {
            teeth_face_uvs.extend_from_slice(u);
        }
    }
    if let Some(q) = group_quads.get("helper-lower-teeth") {
        teeth_quads.extend_from_slice(q);
        if let Some(u) = group_face_uvs.get("helper-lower-teeth") {
            teeth_face_uvs.extend_from_slice(u);
        }
    }
    if !teeth_quads.is_empty() {
        // The teeth's recess behind closed lips and their colour are the ones the
        // canonical pack has always had (`AuxSubmeshTemplate::simple`).
        aux_submeshes.push(AuxSubmeshTemplate {
            face_uvs: teeth_face_uvs,
            default_bone: Some(head_bone),
            ..AuxSubmeshTemplate::simple(
                ashlar_people::cooked::part_names::TEETH,
                "anatomy:teeth",
                teeth_quads,
            )
        });
    }
    if let Some(tongue_quads) = group_quads.get("helper-tongue") {
        let tongue_fuvs = group_face_uvs
            .get("helper-tongue")
            .cloned()
            .unwrap_or_default();
        aux_submeshes.push(AuxSubmeshTemplate {
            face_uvs: tongue_fuvs,
            default_bone: Some(head_bone),
            ..AuxSubmeshTemplate::simple(
                ashlar_people::cooked::part_names::TONGUE,
                "anatomy:tongue",
                tongue_quads.clone(),
            )
        });
    }

    // 6. Landmark-anchored equipment sockets & anatomical capsule colliders.
    let sockets = build_hm08_sockets(
        &name_to_idx,
        &group_verts,
        &positions,
        &body_quads,
        &face_regions,
    );
    let colliders = build_hm08_colliders(&name_to_idx, &body_quads, &joint_indices);

    // 7. Compile MakeHuman/ANNY macrodetails + sculpt targets + 54 CC0 ARKit expressions.
    let mut morphs = Vec::new();
    let macro_dir = mpfb.join("targets/macrodetails");
    load_targets(
        &macro_dir,
        "macro.",
        MorphCategory::Identity,
        v_count,
        &mut morphs,
    )?;

    // Regional body & 14 bilateral CC0 facial sculpt targets (fusing left+right pairs cleanly)
    let combined_sculpts: &[(&str, &[&str])] = &[
        (
            "figure.bust_volume_incr",
            &[
                "targets/breast/female-young-averagemuscle-averageweight-maxcup-averagefirmness.target.gz",
            ],
        ),
        (
            "figure.bust_volume_decr",
            &[
                "targets/breast/female-young-averagemuscle-averageweight-mincup-averagefirmness.target.gz",
            ],
        ),
        (
            "figure.bust_lift_incr",
            &["targets/breast/breast-trans-up.target.gz"],
        ),
        (
            "figure.bust_lift_decr",
            &["targets/breast/breast-trans-down.target.gz"],
        ),
        (
            "figure.bust_spacing_incr",
            &["targets/breast/breast-dist-incr.target.gz"],
        ),
        (
            "figure.bust_spacing_decr",
            &["targets/breast/breast-dist-decr.target.gz"],
        ),
        (
            "figure.bust_firmness_incr",
            &[
                "targets/breast/female-young-averagemuscle-averageweight-averagecup-maxfirmness.target.gz",
            ],
        ),
        (
            "figure.bust_firmness_decr",
            &[
                "targets/breast/female-young-averagemuscle-averageweight-averagecup-minfirmness.target.gz",
            ],
        ),
        (
            "figure.waist_incr",
            &["targets/torso/measure-waist-circ-incr.target.gz"],
        ),
        (
            "figure.waist_decr",
            &["targets/torso/measure-waist-circ-decr.target.gz"],
        ),
        (
            "figure.seat_incr",
            &["targets/buttocks/buttocks-volume-incr.target.gz"],
        ),
        (
            "figure.seat_decr",
            &["targets/buttocks/buttocks-volume-decr.target.gz"],
        ),
        (
            "figure.thigh_incr",
            &["targets/legs/measure-thigh-circ-incr.target.gz"],
        ),
        (
            "figure.thigh_decr",
            &["targets/legs/measure-thigh-circ-decr.target.gz"],
        ),
        (
            "sculpt.torso_width_incr",
            &["targets/torso/torso-scale-horiz-incr.target.gz"],
        ),
        (
            "sculpt.torso_width_decr",
            &["targets/torso/torso-scale-horiz-decr.target.gz"],
        ),
        (
            "sculpt.hip_width_incr",
            &["targets/hip/hip-scale-horiz-incr.target.gz"],
        ),
        (
            "sculpt.hip_width_decr",
            &["targets/hip/hip-scale-horiz-decr.target.gz"],
        ),
        (
            "face.chin_width_incr",
            &["targets/chin/chin-width-incr.target.gz"],
        ),
        (
            "face.chin_width_decr",
            &["targets/chin/chin-width-decr.target.gz"],
        ),
        (
            "face.cheek_height_incr",
            &[
                "targets/cheek/l-cheek-trans-up.target.gz",
                "targets/cheek/r-cheek-trans-up.target.gz",
            ],
        ),
        (
            "face.cheek_height_decr",
            &[
                "targets/cheek/l-cheek-trans-down.target.gz",
                "targets/cheek/r-cheek-trans-down.target.gz",
            ],
        ),
        (
            "face.cupids_bow_incr",
            &["targets/mouth/mouth-cupidsbow-incr.target.gz"],
        ),
        (
            "face.cupids_bow_decr",
            &["targets/mouth/mouth-cupidsbow-decr.target.gz"],
        ),
        (
            "face.face_width_incr",
            &["targets/head/head-scale-horiz-incr.target.gz"],
        ),
        (
            "face.face_width_decr",
            &["targets/head/head-scale-horiz-decr.target.gz"],
        ),
        (
            "face.jaw_width_incr",
            &[
                "targets/chin/chin-bones-incr.target.gz",
                "targets/head/head-angle-out.target.gz",
            ],
        ),
        (
            "face.jaw_width_decr",
            &[
                "targets/chin/chin-bones-decr.target.gz",
                "targets/head/head-angle-in.target.gz",
            ],
        ),
        (
            "face.chin_prom_incr",
            &["targets/chin/chin-prominent-incr.target.gz"],
        ),
        (
            "face.chin_prom_decr",
            &["targets/chin/chin-prominent-decr.target.gz"],
        ),
        (
            "face.chin_height_incr",
            &["targets/chin/chin-height-incr.target.gz"],
        ),
        (
            "face.chin_height_decr",
            &["targets/chin/chin-height-decr.target.gz"],
        ),
        (
            "face.cheekbones_incr",
            &[
                "targets/cheek/l-cheek-bones-incr.target.gz",
                "targets/cheek/r-cheek-bones-incr.target.gz",
            ],
        ),
        (
            "face.cheekbones_decr",
            &[
                "targets/cheek/l-cheek-bones-decr.target.gz",
                "targets/cheek/r-cheek-bones-decr.target.gz",
            ],
        ),
        (
            "face.cheek_full_incr",
            &[
                "targets/cheek/l-cheek-volume-incr.target.gz",
                "targets/cheek/r-cheek-volume-incr.target.gz",
            ],
        ),
        (
            "face.cheek_full_decr",
            &[
                "targets/cheek/l-cheek-volume-decr.target.gz",
                "targets/cheek/r-cheek-volume-decr.target.gz",
            ],
        ),
        (
            "face.nose_width_incr",
            &[
                "targets/nose/nose-scale-horiz-incr.target.gz",
                "targets/nose/nose-nostrils-width-incr.target.gz",
            ],
        ),
        (
            "face.nose_width_decr",
            &[
                "targets/nose/nose-scale-horiz-decr.target.gz",
                "targets/nose/nose-nostrils-width-decr.target.gz",
            ],
        ),
        (
            "face.nose_length_incr",
            &[
                "targets/nose/nose-scale-vert-incr.target.gz",
                "targets/nose/nose-scale-depth-incr.target.gz",
            ],
        ),
        (
            "face.nose_length_decr",
            &[
                "targets/nose/nose-scale-vert-decr.target.gz",
                "targets/nose/nose-scale-depth-decr.target.gz",
            ],
        ),
        (
            "face.nose_bridge_incr",
            &[
                "targets/nose/nose-hump-incr.target.gz",
                "targets/nose/nose-point-down.target.gz",
            ],
        ),
        (
            "face.nose_bridge_decr",
            &[
                "targets/nose/nose-curve-concave.target.gz",
                "targets/nose/nose-point-up.target.gz",
            ],
        ),
        (
            "face.eye_size_incr",
            &[
                "targets/eyes/l-eye-scale-incr.target.gz",
                "targets/eyes/r-eye-scale-incr.target.gz",
            ],
        ),
        (
            "face.eye_size_decr",
            &[
                "targets/eyes/l-eye-scale-decr.target.gz",
                "targets/eyes/r-eye-scale-decr.target.gz",
            ],
        ),
        (
            "face.eye_tilt_incr",
            &[
                "targets/eyes/l-eye-corner2-up.target.gz",
                "targets/eyes/r-eye-corner2-up.target.gz",
            ],
        ),
        (
            "face.eye_tilt_decr",
            &[
                "targets/eyes/l-eye-corner2-down.target.gz",
                "targets/eyes/r-eye-corner2-down.target.gz",
            ],
        ),
        (
            "face.brow_ridge_incr",
            &[
                "targets/eyebrows/eyebrows-trans-forward.target.gz",
                "targets/eyebrows/eyebrows-trans-down.target.gz",
            ],
        ),
        (
            "face.brow_ridge_decr",
            &[
                "targets/eyebrows/eyebrows-trans-backward.target.gz",
                "targets/eyebrows/eyebrows-trans-up.target.gz",
            ],
        ),
        (
            "face.lip_full_incr",
            &[
                "targets/mouth/mouth-upperlip-volume-incr.target.gz",
                "targets/mouth/mouth-lowerlip-volume-incr.target.gz",
            ],
        ),
        (
            "face.lip_full_decr",
            &[
                "targets/mouth/mouth-upperlip-volume-decr.target.gz",
                "targets/mouth/mouth-lowerlip-volume-decr.target.gz",
            ],
        ),
        (
            "face.mouth_width_incr",
            &["targets/mouth/mouth-scale-horiz-incr.target.gz"],
        ),
        (
            "face.mouth_width_decr",
            &["targets/mouth/mouth-scale-horiz-decr.target.gz"],
        ),
    ];
    for &(name, rels) in combined_sculpts {
        if let Some(m) =
            parse_combined_targets(&mpfb, rels, name, MorphCategory::Identity, v_count)?
        {
            morphs.push(m);
        }
    }

    // The shapes species are made of, each reached through a slider the pack declares.
    let sliders = load_species_sliders(&mpfb, v_count, &mut morphs)?;

    // All 54 CC0 faceunits01 ARKit facial expressions!
    let faceunits_dir = data_dir.join("faceunits01/targets/faceunits");
    load_targets(
        &faceunits_dir,
        "",
        MorphCategory::Expression,
        v_count,
        &mut morphs,
    )?;

    let face_region_ids: Vec<u16> = face_regions.iter().map(|r| *r as u16).collect();
    let landmarks = lower_canine_landmarks(&group_verts, &positions);
    let mut pack = BodyPack {
        name: "makehuman-hm08-anny-v3".into(),
        license: "CC0-1.0 AND Apache-2.0".into(),
        regions: RegionDef::standard_humanoid(),
        mesh: CanonicalMesh {
            positions,
            uvs,
            uv_pool: raw_uvs,
            quads: body_quads,
            face_uvs: body_face_uvs,
            face_regions,
            face_region_ids,
            joint_indices,
            joint_weights,
            face_materials: Vec::new(),
            normals: Vec::new(),
            colors: Vec::new(),
        },
        morphs,
        sliders,
        bones,
        sockets,
        colliders,
        landmarks,
        head_swap: Some(HeadSwapSpec {
            head_regions: vec![
                BodyRegion::Scalp as u16,
                BodyRegion::Face as u16,
                BodyRegion::Ears as u16,
                BodyRegion::Neck as u16,
            ],
            head_bone: Some(head_bone),
            held_m: 0.015,
            free_m: 0.07,
        }),
        height_policy: HeightPolicy::default(),
        eyes,
        aux_submeshes,
        materials: Vec::new(),
        images: Vec::new(),
        sways: Vec::new(),
        parts: Vec::new(),
        dyes: Vec::new(),
        traits: Vec::new(),
    };
    populate_standard_landmarks(&mut pack);
    pack.validate()?;
    Ok(pack)
}

/// The sliders the canonical pack declares for species, each with the `MakeHuman` targets
/// it moves towards at +1 and at -1, under `targets/` and without `.target.gz`. A slider
/// with no targets at -1 goes one way, from 0.
const SPECIES_SLIDERS: &[(&str, &[&str], &[&str])] = &[
    (
        "ears.pointed",
        &["ears/l-ear-shape-pointed", "ears/r-ear-shape-pointed"],
        &[],
    ),
    (
        "ears.size",
        &["ears/l-ear-scale-incr", "ears/r-ear-scale-incr"],
        &["ears/l-ear-scale-decr", "ears/r-ear-scale-decr"],
    ),
    (
        "ears.length",
        &["ears/l-ear-scale-vert-incr", "ears/r-ear-scale-vert-incr"],
        &["ears/l-ear-scale-vert-decr", "ears/r-ear-scale-vert-decr"],
    ),
    (
        "ears.depth",
        &["ears/l-ear-scale-depth-incr", "ears/r-ear-scale-depth-incr"],
        &["ears/l-ear-scale-depth-decr", "ears/r-ear-scale-depth-decr"],
    ),
    (
        "ears.angle",
        &["ears/l-ear-rot-backward", "ears/r-ear-rot-backward"],
        &["ears/l-ear-rot-forward", "ears/r-ear-rot-forward"],
    ),
    (
        "ears.wing",
        &["ears/l-ear-wing-incr", "ears/r-ear-wing-incr"],
        &["ears/l-ear-wing-decr", "ears/r-ear-wing-decr"],
    ),
    (
        "ears.lobe",
        &["ears/l-ear-lobe-incr", "ears/r-ear-lobe-incr"],
        &["ears/l-ear-lobe-decr", "ears/r-ear-lobe-decr"],
    ),
    (
        "ears.height",
        &["ears/l-ear-trans-up", "ears/r-ear-trans-up"],
        &["ears/l-ear-trans-down", "ears/r-ear-trans-down"],
    ),
    (
        "ears.flap",
        &["ears/l-ear-flap-incr", "ears/r-ear-flap-incr"],
        &["ears/l-ear-flap-decr", "ears/r-ear-flap-decr"],
    ),
    (
        "head.height",
        &["head/head-scale-vert-incr"],
        &["head/head-scale-vert-decr"],
    ),
    (
        "head.depth",
        &["head/head-scale-depth-incr"],
        &["head/head-scale-depth-decr"],
    ),
    (
        "head.back",
        &["head/head-back-scale-depth-incr"],
        &["head/head-back-scale-depth-decr"],
    ),
    ("head.square", &["head/head-square"], &[]),
    ("head.oval", &["head/head-oval"], &[]),
    (
        "head.inverted_triangle",
        &["head/head-invertedtriangular"],
        &[],
    ),
    (
        "forehead.slope",
        &["forehead/forehead-trans-backward"],
        &["forehead/forehead-trans-forward"],
    ),
    (
        "forehead.height",
        &["forehead/forehead-scale-vert-incr"],
        &["forehead/forehead-scale-vert-decr"],
    ),
    (
        "forehead.temples",
        &["forehead/forehead-temple-incr"],
        &["forehead/forehead-temple-decr"],
    ),
    (
        "brows.angle",
        &["eyebrows/eyebrows-angle-up"],
        &["eyebrows/eyebrows-angle-down"],
    ),
    (
        "eyes.inner_corner",
        &["eyes/l-eye-corner1-up", "eyes/r-eye-corner1-up"],
        &["eyes/l-eye-corner1-down", "eyes/r-eye-corner1-down"],
    ),
    (
        "jaw.forward",
        &["chin/chin-prognathism-incr"],
        &["chin/chin-prognathism-decr"],
    ),
    (
        "jaw.drop",
        &["chin/chin-jaw-drop-incr"],
        &["chin/chin-jaw-drop-decr"],
    ),
    (
        "mouth.forward",
        &["mouth/mouth-trans-forward"],
        &["mouth/mouth-trans-backward"],
    ),
    (
        "mouth.depth",
        &["mouth/mouth-scale-depth-incr"],
        &["mouth/mouth-scale-depth-decr"],
    ),
    (
        "mouth.corners",
        &["mouth/mouth-angles-up"],
        &["mouth/mouth-angles-down"],
    ),
    (
        "nose.flare",
        &["nose/nose-flaring-incr"],
        &["nose/nose-flaring-decr"],
    ),
    (
        "nose.tip",
        &["nose/nose-point-up"],
        &["nose/nose-point-down"],
    ),
    (
        "nose.volume",
        &["nose/nose-volume-incr"],
        &["nose/nose-volume-decr"],
    ),
    (
        "nose.straight",
        &["nose/nose-greek-incr"],
        &["nose/nose-greek-decr"],
    ),
    (
        "cheeks.inner",
        &["cheek/l-cheek-inner-incr", "cheek/r-cheek-inner-incr"],
        &["cheek/l-cheek-inner-decr", "cheek/r-cheek-inner-decr"],
    ),
    (
        "neck.thickness",
        &["neck/measure-neck-circ-incr"],
        &["neck/measure-neck-circ-decr"],
    ),
    (
        "neck.length",
        &["neck/measure-neck-height-incr"],
        &["neck/measure-neck-height-decr"],
    ),
    (
        "torso.vshape",
        &["torso/torso-vshape-incr"],
        &["torso/torso-vshape-decr"],
    ),
    (
        "torso.depth",
        &["torso/torso-scale-depth-incr"],
        &["torso/torso-scale-depth-decr"],
    ),
    (
        "chest.pectorals",
        &["torso/torso-muscle-pectoral-incr"],
        &["torso/torso-muscle-pectoral-decr"],
    ),
    (
        "back.lats",
        &["torso/torso-muscle-dorsi-incr"],
        &["torso/torso-muscle-dorsi-decr"],
    ),
    (
        "shoulders.deltoids",
        &[
            "arms/l-upperarm-shoulder-muscle-incr",
            "arms/r-upperarm-shoulder-muscle-incr",
        ],
        &[
            "arms/l-upperarm-shoulder-muscle-decr",
            "arms/r-upperarm-shoulder-muscle-decr",
        ],
    ),
    (
        "arms.upper_length",
        &["arms/measure-upperarm-length-incr"],
        &["arms/measure-upperarm-length-decr"],
    ),
    (
        "arms.lower_length",
        &["arms/measure-lowerarm-length-incr"],
        &["arms/measure-lowerarm-length-decr"],
    ),
    (
        "arms.thickness",
        &["arms/measure-upperarm-circ-incr"],
        &["arms/measure-upperarm-circ-decr"],
    ),
    (
        "arms.muscle",
        &[
            "arms/l-upperarm-muscle-incr",
            "arms/r-upperarm-muscle-incr",
            "arms/l-lowerarm-muscle-incr",
            "arms/r-lowerarm-muscle-incr",
        ],
        &[
            "arms/l-upperarm-muscle-decr",
            "arms/r-upperarm-muscle-decr",
            "arms/l-lowerarm-muscle-decr",
            "arms/r-lowerarm-muscle-decr",
        ],
    ),
    (
        "legs.upper_length",
        &["legs/measure-upperleg-height-incr"],
        &["legs/measure-upperleg-height-decr"],
    ),
    (
        "legs.lower_length",
        &["legs/measure-lowerleg-height-incr"],
        &["legs/measure-lowerleg-height-decr"],
    ),
    (
        "hands.size",
        &["hands/l-hand-scale-incr", "hands/r-hand-scale-incr"],
        &["hands/l-hand-scale-decr", "hands/r-hand-scale-decr"],
    ),
    (
        "hands.fingers",
        &[
            "hands/l-hand-fingers-length-incr",
            "hands/r-hand-fingers-length-incr",
        ],
        &[
            "hands/l-hand-fingers-length-decr",
            "hands/r-hand-fingers-length-decr",
        ],
    ),
    (
        "feet.size",
        &["feet/l-foot-scale-incr", "feet/r-foot-scale-incr"],
        &["feet/l-foot-scale-decr", "feet/r-foot-scale-decr"],
    ),
];

/// The furthest a species slider goes either way. `MakeHuman`'s own sliders stop at 1; a
/// species may take a shape half as far again.
const SPECIES_SLIDER_REACH: f32 = 1.5;

/// Reads the targets of [`SPECIES_SLIDERS`] into `morphs` as identity shapes named
/// `anatomy.<slider>_incr` and `anatomy.<slider>_decr`, and returns the sliders that reach
/// them. A slider whose targets are all missing is left out.
fn load_species_sliders(
    mpfb: &Path,
    v_count: usize,
    morphs: &mut Vec<MorphTargetDef>,
) -> Result<Vec<SliderDef>> {
    let files = |names: &[&str]| -> Vec<String> {
        names
            .iter()
            .map(|name| format!("targets/{name}.target.gz"))
            .collect()
    };
    let mut sliders = Vec::new();
    for &(name, up, down) in SPECIES_SLIDERS {
        let up_files = files(up);
        let down_files = files(down);
        let up_rel: Vec<&str> = up_files.iter().map(String::as_str).collect();
        let down_rel: Vec<&str> = down_files.iter().map(String::as_str).collect();
        let pos = format!("anatomy.{name}_incr");
        let neg = format!("anatomy.{name}_decr");
        let up_morph =
            parse_combined_targets(mpfb, &up_rel, &pos, MorphCategory::Identity, v_count)?;
        let down_morph = if down.is_empty() {
            None
        } else {
            parse_combined_targets(mpfb, &down_rel, &neg, MorphCategory::Identity, v_count)?
        };
        let rule = match (up_morph, down_morph) {
            (Some(up), Some(down)) => {
                morphs.push(up);
                morphs.push(down);
                SliderRule::Bipolar {
                    pos,
                    neg,
                    bias: 0.0,
                }
            }
            (Some(up), None) if down.is_empty() => {
                morphs.push(up);
                SliderRule::Direct {
                    target: pos,
                    bias: 0.0,
                }
            }
            _ => bail!("the targets of the species slider {name} are missing"),
        };
        let min = if matches!(rule, SliderRule::Direct { .. }) {
            0.0
        } else {
            -SPECIES_SLIDER_REACH
        };
        sliders.push(SliderDef {
            name: name.to_owned(),
            min,
            max: SPECIES_SLIDER_REACH,
            default: 0.0,
            rule,
        });
    }
    Ok(sliders)
}

/// Landmarks on the tips of the lower canines, `canine_lower_l` and `canine_lower_r`, that
/// a species' tusks grow from: on each side, the two highest vertices of the lower teeth
/// between 16 and 24 mm from the midline. Left is the side of `helper-l-eye`.
fn lower_canine_landmarks(
    groups: &HashMap<String, BTreeSet<u32>>,
    positions: &[Vec3],
) -> BTreeMap<String, LandmarkRule> {
    let mut landmarks = BTreeMap::new();
    let Some(teeth) = groups.get("helper-lower-teeth") else {
        return landmarks;
    };
    let left_sign = group_centroid(groups, "helper-l-eye", positions).x.signum();
    for (name, sign) in [
        ("canine_lower_l", left_sign),
        ("canine_lower_r", -left_sign),
    ] {
        let mut side: Vec<u32> = teeth
            .iter()
            .copied()
            .filter(|&v| {
                let x = positions[v as usize].x * sign;
                (0.016..=0.024).contains(&x)
            })
            .collect();
        side.sort_by(|&a, &b| positions[b as usize].y.total_cmp(&positions[a as usize].y));
        side.truncate(2);
        if !side.is_empty() {
            landmarks.insert(
                name.to_owned(),
                LandmarkRule {
                    vertices: side,
                    offset: Vec3::ZERO,
                },
            );
        }
    }
    landmarks
}

fn topo_sort_bones(rig: &BTreeMap<String, RigBoneJson>) -> Result<Vec<String>> {
    let mut out = Vec::with_capacity(rig.len());
    let mut visited = BTreeSet::new();
    while out.len() < rig.len() {
        let mut progressed = false;
        for (name, def) in rig {
            if visited.contains(name) {
                continue;
            }
            if def.parent.is_empty() || visited.contains(&def.parent) {
                visited.insert(name.clone());
                out.push(name.clone());
                progressed = true;
            }
        }
        if !progressed {
            bail!("cycle or missing parent in rig.game_engine.json");
        }
    }
    Ok(out)
}

fn endpoint_to_landmark(
    ep: &RigEndpointJson,
    group_verts: &HashMap<String, BTreeSet<u32>>,
) -> Result<LandmarkRule> {
    let vertices = match ep.strategy.as_str() {
        "CUBE" => {
            let cube = ep
                .cube_name
                .as_deref()
                .context("CUBE strategy missing cube_name")?;
            group_verts
                .get(cube)
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default()
        }
        "MEAN" => ep.vertex_indices.clone(),
        other => bail!("unsupported rig endpoint strategy '{other}'"),
    };
    Ok(LandmarkRule {
        vertices,
        offset: Vec3::ZERO,
    })
}

fn group_centroid(
    group_verts: &HashMap<String, BTreeSet<u32>>,
    name: &str,
    positions: &[Vec3],
) -> Vec3 {
    let Some(verts) = group_verts.get(name) else {
        return Vec3::new(0.0, 0.72, 0.0);
    };
    let mut sum = Vec3::ZERO;
    for &v in verts {
        sum += positions[v as usize];
    }
    sum / (verts.len().max(1) as f32)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn classify_body_quad(
    quad: [u32; 4],
    positions: &[Vec3],
    joint_indices: &[[u16; 4]],
    bone_names: &[String],
    head_center: Vec3,
    eye_y: f32,
) -> BodyRegion {
    let p0 = positions[quad[0] as usize];
    let p1 = positions[quad[1] as usize];
    let p2 = positions[quad[2] as usize];
    let p3 = positions[quad[3] as usize];
    let center = (p0 + p1 + p2 + p3) * 0.25;
    let normal = (p1 - p0).cross(p2 - p0).normalize_or(Vec3::Z);
    // The region is the first corner's first bone's, as the canonical pack's has always
    // been: the garments' cuts are drawn to these borders.
    let primary_bone = bone_names
        .get(joint_indices[quad[0] as usize][0] as usize)
        .map_or("pelvis", String::as_str);

    match primary_bone {
        "head" => {
            if center.y < eye_y - 0.085 && center.z < head_center.z + 0.04 {
                BodyRegion::Neck
            } else if center.x.abs() > 0.072
                && center.y > eye_y - 0.055
                && center.y < eye_y + 0.025
                && center.z < head_center.z + 0.05
            {
                BodyRegion::Ears
            } else if (center.z > head_center.z + 0.02 && center.y > eye_y + 0.052)
                || (center.z <= head_center.z + 0.02 && center.y > eye_y - 0.042)
            {
                BodyRegion::Scalp
            } else {
                BodyRegion::Face
            }
        }
        "neck_01" => BodyRegion::Neck,
        "spine_02" | "spine_03" => {
            if normal.z >= 0.0 {
                BodyRegion::Chest
            } else {
                BodyRegion::UpperBack
            }
        }
        "spine_01" => {
            if normal.z >= 0.0 {
                BodyRegion::Abdomen
            } else {
                BodyRegion::LowerBack
            }
        }
        "clavicle_l" => BodyRegion::ShoulderL,
        "clavicle_r" => BodyRegion::ShoulderR,
        "upperarm_l" => {
            if center.x < 0.25 {
                BodyRegion::ShoulderL
            } else {
                BodyRegion::UpperArmL
            }
        }
        "upperarm_r" => {
            if center.x > -0.25 {
                BodyRegion::ShoulderR
            } else {
                BodyRegion::UpperArmR
            }
        }
        "lowerarm_l" => BodyRegion::ForearmL,
        "lowerarm_r" => BodyRegion::ForearmR,
        "thigh_l" => BodyRegion::ThighL,
        "thigh_r" => BodyRegion::ThighR,
        "calf_l" => BodyRegion::ShinL,
        "calf_r" => BodyRegion::ShinR,
        "foot_l" | "foot_r" | "ball_l" | "ball_r" => BodyRegion::Feet,
        other if other.ends_with("_l") => BodyRegion::HandL,
        other if other.ends_with("_r") => BodyRegion::HandR,
        _ => BodyRegion::Pelvis,
    }
}

#[allow(clippy::too_many_lines)]
fn build_hm08_sockets(
    bones: &HashMap<String, u16>,
    group_verts: &HashMap<String, BTreeSet<u32>>,
    positions: &[Vec3],
    body_quads: &[[u32; 4]],
    face_regions: &[BodyRegion],
) -> Vec<SocketTemplate> {
    let cube = |name: &str, offset: Vec3| -> LandmarkRule {
        LandmarkRule {
            vertices: group_verts
                .get(name)
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default(),
            offset,
        }
    };

    // Find extreme surface vertices in specific anatomical regions for flush sockets.
    let extreme_in_region = |target: BodyRegion, dir: Vec3, offset: Vec3| -> LandmarkRule {
        let mut best_v = 0u32;
        let mut best_dot = f32::NEG_INFINITY;
        for (q, &r) in body_quads.iter().zip(face_regions) {
            if r != target {
                continue;
            }
            for &vi in q {
                let d = positions[vi as usize].dot(dir);
                if d > best_dot {
                    best_dot = d;
                    best_v = vi;
                }
            }
        }
        LandmarkRule {
            vertices: vec![best_v],
            offset,
        }
    };

    let b = |name: &str| bones.get(name).copied().unwrap_or(0);
    let fwd = |base: &LandmarkRule, dir: Vec3| FrameRule {
        forward_target: LandmarkRule {
            vertices: base.vertices.clone(),
            offset: base.offset + dir,
        },
        up_hint: Vec3::Y,
    };

    let hand_r = cube("joint-r-hand-2", Vec3::new(0.0, -0.02, 0.02));
    let hand_l = cube("joint-l-hand-2", Vec3::new(0.0, -0.02, 0.02));
    let forearm_l = extreme_in_region(
        BodyRegion::ForearmL,
        Vec3::new(0.8, 0.2, -0.4),
        Vec3::new(0.02, 0.0, 0.0),
    );
    let forearm_r = extreme_in_region(
        BodyRegion::ForearmR,
        Vec3::new(-0.8, 0.2, -0.4),
        Vec3::new(-0.02, 0.0, 0.0),
    );
    let back_primary = extreme_in_region(
        BodyRegion::UpperBack,
        Vec3::new(0.0, 0.1, -1.0),
        Vec3::new(0.0, 0.0, -0.02),
    );
    // The three back sockets share one place and the pendant is the chest's, as the
    // canonical pack has always had them.
    let back_secondary = back_primary.clone();
    let back_pack = back_primary.clone();
    let chest_front = extreme_in_region(
        BodyRegion::Chest,
        Vec3::new(0.0, 0.1, 1.0),
        Vec3::new(0.0, 0.0, 0.015),
    );
    let neck_pendant = chest_front.clone();
    let hip_l = extreme_in_region(
        BodyRegion::Pelvis,
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.02, 0.0, 0.0),
    );
    let hip_r = extreme_in_region(
        BodyRegion::Pelvis,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(-0.02, 0.0, 0.0),
    );
    let belt_front = extreme_in_region(
        BodyRegion::Pelvis,
        Vec3::new(0.0, 0.1, 1.0),
        Vec3::new(0.0, 0.0, 0.015),
    );
    let belt_back = extreme_in_region(
        BodyRegion::Pelvis,
        Vec3::new(0.0, 0.1, -1.0),
        Vec3::new(0.0, 0.0, -0.015),
    );
    let crown = extreme_in_region(BodyRegion::Scalp, Vec3::Y, Vec3::ZERO);
    let visor = extreme_in_region(BodyRegion::Face, Vec3::Z, Vec3::new(0.0, 0.01, 0.01));
    let shoulder_l = cube("joint-l-shoulder", Vec3::new(0.02, 0.04, 0.0));
    let shoulder_r = cube("joint-r-shoulder", Vec3::new(-0.02, 0.04, 0.0));

    vec![
        SocketTemplate::standard(
            SocketId::HandGripR,
            b("hand_r"),
            hand_r.clone(),
            fwd(&hand_r, Vec3::Z),
        ),
        SocketTemplate::standard(
            SocketId::HandGripL,
            b("hand_l"),
            hand_l.clone(),
            fwd(&hand_l, Vec3::Z),
        ),
        SocketTemplate::standard(
            SocketId::ForearmShieldL,
            b("lowerarm_l"),
            forearm_l.clone(),
            fwd(&forearm_l, Vec3::X),
        ),
        SocketTemplate::standard(
            SocketId::ForearmShieldR,
            b("lowerarm_r"),
            forearm_r.clone(),
            fwd(&forearm_r, Vec3::NEG_X),
        ),
        SocketTemplate::standard(
            SocketId::BackPrimary,
            b("spine_03"),
            back_primary.clone(),
            fwd(&back_primary, Vec3::NEG_Z),
        ),
        SocketTemplate::standard(
            SocketId::BackSecondary,
            b("spine_03"),
            back_secondary.clone(),
            fwd(&back_secondary, Vec3::NEG_Z),
        ),
        SocketTemplate::standard(
            SocketId::BackPack,
            b("spine_03"),
            back_pack.clone(),
            fwd(&back_pack, Vec3::NEG_Z),
        ),
        SocketTemplate::standard(
            SocketId::HipLeft,
            b("pelvis"),
            hip_l.clone(),
            fwd(&hip_l, Vec3::Z),
        ),
        SocketTemplate::standard(
            SocketId::HipRight,
            b("pelvis"),
            hip_r.clone(),
            fwd(&hip_r, Vec3::Z),
        ),
        SocketTemplate::standard(
            SocketId::BeltFront,
            b("pelvis"),
            belt_front.clone(),
            fwd(&belt_front, Vec3::Z),
        ),
        SocketTemplate::standard(
            SocketId::BeltBack,
            b("pelvis"),
            belt_back.clone(),
            fwd(&belt_back, Vec3::NEG_Z),
        ),
        SocketTemplate::standard(
            SocketId::HeadCrown,
            b("head"),
            crown.clone(),
            fwd(&crown, Vec3::Z),
        ),
        SocketTemplate::standard(
            SocketId::FaceVisor,
            b("head"),
            visor.clone(),
            fwd(&visor, Vec3::Z),
        ),
        SocketTemplate::standard(
            SocketId::NeckPendant,
            b("spine_03"),
            neck_pendant.clone(),
            fwd(&neck_pendant, Vec3::Z),
        ),
        SocketTemplate::standard(
            SocketId::ShoulderL,
            b("upperarm_l"),
            shoulder_l.clone(),
            fwd(&shoulder_l, Vec3::Z),
        ),
        SocketTemplate::standard(
            SocketId::ShoulderR,
            b("upperarm_r"),
            shoulder_r.clone(),
            fwd(&shoulder_r, Vec3::Z),
        ),
        SocketTemplate::standard(
            SocketId::ChestEmblem,
            b("spine_03"),
            chest_front.clone(),
            fwd(&chest_front, Vec3::Z),
        ),
    ]
}

fn build_hm08_colliders(
    bones: &HashMap<String, u16>,
    body_quads: &[[u32; 4]],
    joint_indices: &[[u16; 4]],
) -> Vec<ColliderTemplate> {
    let target_bones = [
        "pelvis",
        "spine_01",
        "spine_03",
        "head",
        "upperarm_l",
        "lowerarm_l",
        "upperarm_r",
        "lowerarm_r",
        "thigh_l",
        "calf_l",
        "thigh_r",
        "calf_r",
    ];
    let mut bone_verts: HashMap<u16, BTreeSet<u32>> = HashMap::new();
    for q in body_quads {
        for &vi in q {
            let b_idx = joint_indices[vi as usize][0];
            bone_verts.entry(b_idx).or_default().insert(vi);
        }
    }

    let mut out = Vec::new();
    for name in target_bones {
        if let Some(&b_idx) = bones.get(name) {
            let samples: Vec<u32> = bone_verts
                .get(&b_idx)
                .map(|s| s.iter().step_by(4).copied().collect())
                .unwrap_or_default();
            out.push(ColliderTemplate {
                name: name.into(),
                bone: b_idx,
                sample_vertices: samples,
            });
        }
    }
    out
}

fn parse_obj_face_corner(token: &str) -> Result<(u32, Option<u32>)> {
    let mut segs = token.split('/');
    let vi: u32 = segs
        .next()
        .context("missing face vertex index")?
        .parse::<u32>()?
        .checked_sub(1)
        .context("1-based OBJ vertex index must be >= 1")?;
    let ti = segs
        .next()
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u32>().ok().and_then(|v| v.checked_sub(1)));
    Ok((vi, ti))
}

fn load_targets(
    dir: &Path,
    prefix: &str,
    category: MorphCategory,
    v_count: usize,
    out: &mut Vec<MorphTargetDef>,
) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|d| d.path()))
        .collect();
    entries.sort();

    // The targets directly in `dir`; those in directories under it are not the pack's.
    for path in entries {
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.is_file() && (fname.ends_with(".target") || fname.ends_with(".target.gz")) {
            let stem = fname.trim_end_matches(".gz").trim_end_matches(".target");
            let name = format!("{prefix}{stem}");
            if let Some(morph) = parse_target_file(&path, &name, category, v_count)? {
                out.push(morph);
            }
        }
    }
    Ok(())
}

fn parse_combined_targets(
    base_dir: &Path,
    rel_paths: &[&str],
    name: &str,
    category: MorphCategory,
    v_count: usize,
) -> Result<Option<MorphTargetDef>> {
    let mut dense = vec![Vec3::ZERO; v_count];
    let mut any = false;
    for &rel in rel_paths {
        let path = base_dir.join(rel);
        if !path.exists() {
            continue;
        }
        if let Some(m) = parse_target_file(&path, name, category, v_count)? {
            for &d in &m.deltas {
                if let Some(slot) = dense.get_mut(d.vertex as usize) {
                    *slot += m.decode_delta(d);
                    any = true;
                }
            }
        }
    }
    if !any {
        return Ok(None);
    }
    let def = MorphTargetDef::from_dense(name, category, &dense, 1e-4);
    if def.deltas.is_empty() {
        Ok(None)
    } else {
        Ok(Some(def))
    }
}

fn parse_target_file(
    path: &Path,
    name: &str,
    category: MorphCategory,
    v_count: usize,
) -> Result<Option<MorphTargetDef>> {
    let text = if path.extension().and_then(|s| s.to_str()) == Some("gz") {
        let file = fs::File::open(path)?;
        let mut gz = GzDecoder::new(file);
        let mut s = String::new();
        gz.read_to_string(&mut s)?;
        s
    } else {
        fs::read_to_string(path)?
    };

    let mut dense = vec![Vec3::ZERO; v_count];
    let mut any = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(idx_s) = parts.next() else { continue };
        let Ok(idx) = idx_s.parse::<usize>() else {
            continue;
        };
        let (Some(dx), Some(dy), Some(dz)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if let (Ok(x), Ok(y), Ok(z)) = (dx.parse::<f32>(), dy.parse::<f32>(), dz.parse::<f32>())
            && idx < v_count
        {
            // MakeHuman targets are in decimetres -> metres.
            let v = Vec3::new(x, y, z) * 0.1;
            if v.length_squared() > 1e-10 {
                dense[idx] = v;
                any = true;
            }
        }
    }
    if !any {
        return Ok(None);
    }
    let def = MorphTargetDef::from_dense(name, category, &dense, 1e-4);
    if def.deltas.is_empty() {
        Ok(None)
    } else {
        Ok(Some(def))
    }
}

fn dump_textures(character: &Path, out_dir: &Path, pack: &Path, size: u32) -> Result<()> {
    use ashlar_people_skin::{
        CanonicalSkinCache, RgbaImage, generate_eye_texture, generate_eyebrow_texture,
        generate_skin_textures_cached,
    };

    let bytes = fs::read(pack).with_context(|| format!("reading {}", pack.display()))?;
    let pack = decode_body_pack(&bytes)?;
    let spec: ashlar_people::CharacterSpec = serde_json::from_str(
        &fs::read_to_string(character)
            .with_context(|| format!("reading {}", character.display()))?,
    )?;
    let started = std::time::Instant::now();
    let cache = CanonicalSkinCache::build(&pack.mesh, size);
    println!("cache: {:.2?}", started.elapsed());
    let started = std::time::Instant::now();
    let skin = generate_skin_textures_cached(
        &cache,
        &spec.appearance,
        None,
        spec.phenotype.age,
        spec.seed,
    );
    println!("bake:  {:.2?}", started.elapsed());
    fs::create_dir_all(out_dir)?;
    let save = |name: &str, map: &RgbaImage| -> Result<()> {
        let path = out_dir.join(name);
        image::RgbaImage::from_raw(map.width, map.height, map.data.clone())
            .context("map size does not match its data")?
            .save(&path)?;
        println!("{}", path.display());
        Ok(())
    };
    save("skin_albedo.png", &skin.albedo)?;
    save("skin_normal.png", &skin.normal)?;
    save("skin_orm.png", &skin.orm)?;
    save("eye.png", &generate_eye_texture(&spec.appearance, 1024))?;
    save(
        "eyebrow.png",
        &generate_eyebrow_texture(&spec.appearance, 512),
    )?;
    save(
        "hair_cards.png",
        &ashlar_people_skin::generate_hair_card_atlas(&spec.appearance, 1024).albedo,
    )?;
    save(
        "beard_cards.png",
        &ashlar_people_skin::generate_beard_card_atlas(&spec.appearance, 1024).albedo,
    )?;
    Ok(())
}
