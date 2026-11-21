//! Making the placed things and adding them to a building, each the way the game says.
//!
//! The library has no word for "takeable". The game's content step passes a closure that
//! looks at each placement and its metadata and answers a [`Disposition`]: merged into the
//! room's storey group, instanced loose on a file shared with every placement of the same
//! variant, or unique loose on a file of its own.

use std::collections::{BTreeMap, BTreeSet};

use ashlar::furnish::FurnishRoom;
use ashlar::{
    Building, Geometry, Instance, Occlusion, Part, Shape, Side, ThingFile, ThingLook, ThingMeta,
    ThingRef, ValidationError, ZoneId,
};

use crate::Kit;
use crate::arrange::refused;
use crate::class::ThingClass;
use crate::dress::Placement;
use crate::family::{Family, Thing, ThingRequest};
use crate::id::{SplitMix64, fnv1a};

/// The tint steps a shared file's placements are given, one a channel: three of the seven
/// steps `ashlar-bevy` packs into a piece's `MeshTag`.
const TINTS: [f32; 3] = [0.95, 1.05, 1.15];

/// How the game's content step draws one placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    /// Into the room's storey merge group: cheapest, static for good.
    Merged,
    /// Its own entity on a file shared by every placement of the same variant.
    Instanced,
    /// Its own entity on a file of its own.
    Unique,
}

/// What `apply` hands back.
#[derive(Clone, Debug)]
pub struct Dressed {
    /// The building with the merged things as parts and instances and the loose things as
    /// `ThingRef`s.
    pub building: Building,
    /// Every thing file the loose things name, each once.
    pub files: Vec<ThingFile>,
    /// How many placements were merged.
    pub merged: usize,
    /// How many placements are loose.
    pub loose: usize,
}

/// How a loose thing file is baked: the sky it sees, and the class it is cooked over.
#[derive(Clone, Debug, PartialEq)]
pub struct Exposure {
    /// Multiplies every element's sky visibility, `0..=1`; 1 is the open sky.
    pub sky: f32,
    /// A class to cook over in place of the family's, or `None`.
    pub class: Option<ThingClass>,
}

impl Exposure {
    /// The open sky and the family's class: what [`apply`] bakes.
    pub const OPEN: Self = Self {
        sky: 1.0,
        class: None,
    };

    /// Indoors: `sky` and the family's class.
    #[must_use]
    pub fn indoors(sky: f32) -> Self {
        Self { sky, class: None }
    }

    /// Whether this is [`Exposure::OPEN`]: a file baked so keeps [`apply`]'s digest.
    fn is_open(&self) -> bool {
        self == &Self::OPEN
    }
}

/// One more file to write beside a loose thing's own: the same request in another state, or
/// under another exposure, at `{dir}/{family}/{digest}@{suffix}.ashlar`.
#[derive(Clone, Debug, PartialEq)]
pub struct Twin {
    /// `lit`, `open`.
    pub suffix: String,
    /// States set over the request's.
    pub state: BTreeMap<String, String>,
    /// `None` keeps the placement's exposure.
    pub exposure: Option<Exposure>,
}

/// What [`apply_with`] bakes each loose placement's file with.
pub struct ApplyOptions<'a> {
    /// The folder the thing files go under.
    pub dir: &'a str,
    /// The exposure of each placement's file. [`apply`] passes `|_| Exposure::OPEN`.
    pub exposure: &'a dyn Fn(&Placement) -> Exposure,
    /// The twins each loose placement's file is written with; [`apply`] passes none.
    pub twins: &'a dyn Fn(&Placement, &ThingMeta) -> Vec<Twin>,
}

/// Make every placement's thing and add it to `building` as `dispose` says: [`apply_with`]
/// under the open sky, with no twins.
///
/// # Errors
///
/// As [`apply_with`].
pub fn apply(
    building: Building,
    placements: &[Placement],
    kit: &Kit,
    rooms: &[FurnishRoom],
    dir: &str,
    dispose: &dyn Fn(&Placement, &ThingMeta) -> Disposition,
) -> Result<Dressed, ValidationError> {
    apply_with(
        building,
        placements,
        kit,
        rooms,
        &ApplyOptions {
            dir,
            exposure: &|_| Exposure::OPEN,
            twins: &|_, _| Vec::new(),
        },
        dispose,
    )
}

/// Make every placement's thing and add it to `building` as `dispose` says, each loose file
/// baked under its placement's exposure and written with its twins.
///
/// Merged: one part per variant and room, `thing:{room}:{digest}`, elements zoned to the room,
/// interior, placed by an instance named by the placement id in the room's storey group
/// (from `rooms`). Jointed elements and grid cloth ([`ashlar::Shape::Grid`]) stay standalone,
/// as does an element the family marked so; every other element unions into the group.
/// Instanced: the request's seed folded to `seed % family.variants()` (a placement a rule or
/// a surface request made is folded already, so this changes only a seed given by hand), the
/// file at `{dir}/{family with ':' as '-'}/{digest}.ashlar`, the look from
/// [`Placement::look`] (tint one of the `MeshTag` steps 0.95, 1.05 or 1.15 a channel, wear
/// from the request, the look seed's low three bits). Unique: the file at
/// `{dir}/{family}/{digest of the whole request}.ashlar`. The digest is FNV-1a 64 of
/// [`ThingRequest::key`], in hex.
///
/// An exposure that is not [`Exposure::OPEN`] is part of the file's digest
/// (`{key}|sky={sky:.6}|class={id}`), so the same variant indoors and outdoors is two files
/// and an open placement keeps [`apply`]'s digest. Every element of a file that is not open
/// has its sky visibility multiplied by the exposure's `sky`, its ambient factor kept, and
/// a file with an exposure class is cooked over that class's ladder and named by it in its
/// `ThingRef`. A twin is the same placement's request with the twin's states set over its
/// own, under the twin's exposure or the placement's, at the twin path: its own file's path
/// with `.ashlar` replaced by `@{suffix}.ashlar`. [`Dressed::files`] lists the twins after
/// their own file.
///
/// A thing file is a building of one part and one instance, binding each slot the part
/// wears as `building` binds it, cooked over its class's ladder. Every placement of a
/// request is made once.
///
/// # Errors
///
/// At `things[{id}]`: a family the kit lacks (`.family`), a request it refuses
/// (`.request`), a slot `building` does not bind (`.materials[{slot}]`), or a merged thing
/// whose host is a loose placement (`.host`): it would hang in the air once its host is
/// taken. Then whatever the dressed building or a thing file refuses when built.
#[allow(
    clippy::too_many_lines,
    reason = "decides every placement, then adds each merged or loose with its twins"
)]
pub fn apply_with(
    building: Building,
    placements: &[Placement],
    kit: &Kit,
    rooms: &[FurnishRoom],
    options: &ApplyOptions<'_>,
    dispose: &dyn Fn(&Placement, &ThingMeta) -> Disposition,
) -> Result<Dressed, ValidationError> {
    let mut recipe = building.into_recipe();
    let palette = recipe.materials.clone();
    let mut made: BTreeMap<String, Thing> = BTreeMap::new();
    let mut merged_parts = BTreeSet::new();
    let mut files: Vec<ThingFile> = Vec::new();
    let mut file_at: BTreeMap<String, usize> = BTreeMap::new();
    let (mut merged, mut loose) = (0, 0);
    // Every placement's disposition first, so a merged thing on a loose host is refused
    // before anything is added.
    let mut decided = Vec::with_capacity(placements.len());
    for placement in placements {
        let path = format!("things[{}]", placement.id);
        let family = kit.get(&placement.family).ok_or_else(|| {
            refused(
                &format!("{path}.family"),
                format!("the kit has no family {:?}", placement.family),
            )
        })?;
        let thing = make(&mut made, family.as_ref(), &placement.request, &path)?;
        decided.push((
            family.clone(),
            thing.meta.clone(),
            dispose(placement, &thing.meta),
        ));
    }
    let loose_ids: BTreeSet<&str> = placements
        .iter()
        .zip(&decided)
        .filter(|(_, (_, _, disposition))| *disposition != Disposition::Merged)
        .map(|(placement, _)| placement.id.as_str())
        .collect();
    for (placement, (_, _, disposition)) in placements.iter().zip(&decided) {
        if *disposition == Disposition::Merged
            && placement
                .host
                .as_deref()
                .is_some_and(|host| loose_ids.contains(host))
        {
            return Err(refused(
                &format!("things[{}].host", placement.id),
                "a merged thing stands on a loose one, and would hang in the air once its host \
                 is taken"
                    .into(),
            ));
        }
    }
    for (placement, (family, meta, disposition)) in placements.iter().zip(decided) {
        let path = format!("things[{}]", placement.id);
        let family = family.as_ref();
        match disposition {
            Disposition::Merged => {
                let thing = make(&mut made, family, &placement.request, &path)?;
                let digest = digest(&placement.request, family);
                let room = placement.room.as_deref();
                let part_id = format!("thing:{}:{digest}", room.unwrap_or("outdoors"));
                if merged_parts.insert(part_id.clone()) {
                    recipe.parts.push(merged_part(&thing.part, &part_id, room));
                }
                let mut instance =
                    Instance::new(placement.id.as_str(), &part_id).placed(placement.pose);
                if let Some(group) = room
                    .and_then(|room| rooms.iter().find(|r| r.id == room))
                    .and_then(|room| room.group.as_ref())
                {
                    instance = instance.group(group);
                }
                recipe.instances.push(instance);
                merged += 1;
            }
            Disposition::Instanced | Disposition::Unique => {
                let (request, look) = if disposition == Disposition::Instanced {
                    let variants = u64::from(family.variants().max(1));
                    let folded = ThingRequest {
                        seed: placement.request.seed % variants,
                        ..placement.request.clone()
                    };
                    (folded, look_of(placement.look, placement.request.wear))
                } else {
                    (placement.request.clone(), ThingLook::default())
                };
                let exposure = (options.exposure)(placement);
                let class = exposure
                    .class
                    .clone()
                    .unwrap_or_else(|| family.class().clone());
                let digest = exposed_digest(&request, family, &exposure);
                let asset = file_path(options.dir, family.id(), &digest, None);
                let mut written = |asset: &str,
                                   request: &ThingRequest,
                                   exposure: &Exposure,
                                   files: &mut Vec<ThingFile>|
                 -> Result<(), ValidationError> {
                    if file_at.contains_key(asset) {
                        return Ok(());
                    }
                    let thing = make(&mut made, family, request, &path)?;
                    file_at.insert(asset.to_owned(), files.len());
                    files.push(thing_file(
                        asset, family, &thing, exposure, &palette, &path,
                    )?);
                    Ok(())
                };
                written(&asset, &request, &exposure, &mut files)?;
                for twin in (options.twins)(placement, &meta) {
                    let mut twinned = request.clone();
                    twinned.state.extend(twin.state.clone());
                    let exposure = twin.exposure.clone().unwrap_or_else(|| exposure.clone());
                    let at = file_path(options.dir, family.id(), &digest, Some(&twin.suffix));
                    written(&at, &twinned, &exposure, &mut files)?;
                }
                let thing = make(&mut made, family, &request, &path)?;
                recipe.things.push(ThingRef {
                    id: placement.id.as_str().to_owned(),
                    asset,
                    pose: placement.pose,
                    room: placement.room.clone(),
                    kind: thing.meta.kind.clone(),
                    class: class.id.clone(),
                    tags: thing.meta.tags.clone(),
                    reach: class.reach(),
                    look,
                });
                loose += 1;
            }
        }
    }
    Ok(Dressed {
        building: recipe.build()?,
        files,
        merged,
        loose,
    })
}

/// The thing for `request`, made once; its metadata carries the family's id, kind and class.
fn make(
    made: &mut BTreeMap<String, Thing>,
    family: &dyn Family,
    request: &ThingRequest,
    path: &str,
) -> Result<Thing, ValidationError> {
    let key = request.key(family.id());
    if let Some(thing) = made.get(&key) {
        return Ok(thing.clone());
    }
    request.check_states(family.states(), &format!("{path}.request"))?;
    let mut thing = family.make(request)?;
    family.id().clone_into(&mut thing.meta.family);
    family.kind().clone_into(&mut thing.meta.kind);
    thing.meta.class.clone_from(&family.class().id);
    made.insert(key, thing.clone());
    Ok(thing)
}

/// FNV-1a 64 of the request's key, sixteen hex digits.
fn digest(request: &ThingRequest, family: &dyn Family) -> String {
    format!("{:016x}", fnv1a(&request.key(family.id())))
}

/// [`digest`], with an exposure that is not open folded in.
fn exposed_digest(request: &ThingRequest, family: &dyn Family, exposure: &Exposure) -> String {
    if exposure.is_open() {
        return digest(request, family);
    }
    let class = exposure
        .class
        .as_ref()
        .map_or(family.class().id.as_str(), |class| class.id.as_str());
    let key = format!(
        "{}|sky={:.6}|class={class}",
        request.key(family.id()),
        exposure.sky
    );
    format!("{:016x}", fnv1a(&key))
}

/// `{dir}/{family with ':' as '-'}/{digest}.ashlar`, or `…/{digest}@{suffix}.ashlar` for a
/// twin.
fn file_path(dir: &str, family: &str, digest: &str, twin: Option<&str>) -> String {
    let family = family.replace(':', "-");
    let dir = dir.trim_end_matches('/');
    let name = twin.map_or_else(
        || format!("{digest}.ashlar"),
        |suffix| format!("{digest}@{suffix}.ashlar"),
    );
    if dir.is_empty() {
        format!("{family}/{name}")
    } else {
        format!("{dir}/{family}/{name}")
    }
}

/// The look of an instanced placement, from the draw before its seed was folded.
fn look_of(seed: u64, wear: f64) -> ThingLook {
    let mut rng = SplitMix64::new(seed ^ fnv1a("look"));
    let mut step = || TINTS[usize::try_from(rng.next_u64() % 3).unwrap_or(0)];
    #[allow(
        clippy::cast_possible_truncation,
        reason = "wear is within 0..=1, checked before the thing was made"
    )]
    let wear = wear as f32;
    ThingLook {
        tint: [step(), step(), step()],
        wear,
        seed: u8::try_from(seed & 7).unwrap_or(0),
    }
}

/// A family's part as a merged part of a room: renamed, zoned to the room, interior.
fn merged_part(part: &Part, id: &str, room: Option<&str>) -> Part {
    let mut part = part.clone();
    id.clone_into(&mut part.id);
    for element in &mut part.elements {
        if let Some(room) = room {
            element.zone = ZoneId::Room(room.to_owned());
        }
        element.side = Side::Interior;
        if element.joint.is_some() || has_grid(&element.geometry) {
            element.standalone = true;
        }
    }
    part
}

/// Whether any solid of `geometry` is a grid: cloth, a page, a cushion. A boolean over a
/// thin sheet resting a millimetre off a mattress asks the kernel the most for the least, so
/// cloth stays out of the union.
fn has_grid(geometry: &Geometry) -> bool {
    match &geometry.shape {
        Shape::Grid { .. } => true,
        Shape::Difference { solid, .. }
        | Shape::Array { solid, .. }
        | Shape::Mirror { solid, .. }
        | Shape::Deform { solid, .. } => has_grid(solid),
        Shape::Union { solids } | Shape::Intersection { solids } => solids.iter().any(has_grid),
        _ => false,
    }
}

/// The file of one loose thing: a building of its part alone, bound as the host binds it,
/// baked under `exposure` and cooked over its class's ladder.
fn thing_file(
    asset: &str,
    family: &dyn Family,
    thing: &Thing,
    exposure: &Exposure,
    palette: &BTreeMap<String, ashlar::Binding>,
    path: &str,
) -> Result<ThingFile, ValidationError> {
    let mut part = thing.part.clone();
    part.id = format!("thing:{}", family.id());
    if !exposure.is_open() {
        for element in &mut part.elements {
            let (ambient, sky) = element
                .occlusion
                .map_or((1.0, 1.0), |occlusion| (occlusion.ambient, occlusion.sky));
            element.occlusion = Some(Occlusion::new(ambient, sky * exposure.sky));
        }
    }
    let name = asset
        .rsplit('/')
        .next()
        .unwrap_or(asset)
        .trim_end_matches(".ashlar");
    let mut builder = Building::builder(format!("{}/{name}", family.id()));
    for slot in part.slots() {
        let binding = palette.get(slot).ok_or_else(|| {
            refused(
                &format!("{path}.materials[{slot}]"),
                "the building binds no material to this slot of the thing".into(),
            )
        })?;
        builder = builder.binding(slot, binding.clone());
    }
    let building = builder
        .instance(Instance::new("thing", &part.id))
        .part(part)
        .build()?;
    let class = exposure.class.as_ref().unwrap_or_else(|| family.class());
    let (ladder, shadows) = class.ladder();
    let mut meta = thing.meta.clone();
    meta.class.clone_from(&class.id);
    Ok(ThingFile {
        path: asset.to_owned(),
        building,
        ladder,
        shadows,
        meta,
    })
}
