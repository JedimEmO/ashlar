//! Making the placed things and adding them to a building, each the way the game says.
//!
//! The library has no word for "takeable". The game's content step passes a closure that
//! looks at each placement and its metadata and answers a [`Disposition`]: merged into the
//! room's storey group, instanced loose on a file shared with every placement of the same
//! variant, or unique loose on a file of its own.

use std::collections::{BTreeMap, BTreeSet};

use ashlar::furnish::FurnishRoom;
use ashlar::{
    Building, Geometry, Instance, Part, Shape, Side, ThingFile, ThingLook, ThingMeta, ThingRef,
    ValidationError, ZoneId,
};

use crate::Kit;
use crate::arrange::refused;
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

/// Make every placement's thing and add it to `building` as `dispose` says.
///
/// Merged: one part per variant and room, `thing:{room}:{digest}`, elements zoned to the room,
/// interior, placed by an instance named by the placement id in the room's storey group
/// (from `rooms`). Jointed elements and grid cloth ([`ashlar::Shape::Grid`]) stay standalone,
/// as does an element the family marked so; every other element unions into the group.
/// Instanced: the request's seed folded to `seed % family.variants()` (a placement a rule or
/// a surface request made is folded already, so this changes only a seed given by hand), the
/// file at `{dir}/{family with ':' as '-'}/{digest}.ashlar`, the look from
/// [`Placement::look`] (tint one of the `MeshTag` steps 0.95, 1.05 or 1.15 a channel, wear
/// from the request, the look seed's low three bits). Unique: the file at `{dir}/{family}/{digest of the whole request}.ashlar`.
/// The digest is FNV-1a 64 of [`ThingRequest::key`], in hex.
///
/// A thing file is a building of one part and one instance, binding each slot the part
/// wears as `building` binds it, cooked over its class's ladder. Every placement of a
/// request is made once.
///
/// # Errors
///
/// At `things[{id}]`: a family the kit lacks (`.family`), a request it refuses
/// (`.request`), or a slot `building` does not bind (`.materials[{slot}]`); then whatever
/// the dressed building or a thing file refuses when built.
pub fn apply(
    building: Building,
    placements: &[Placement],
    kit: &Kit,
    rooms: &[FurnishRoom],
    dir: &str,
    dispose: &dyn Fn(&Placement, &ThingMeta) -> Disposition,
) -> Result<Dressed, ValidationError> {
    let mut recipe = building.into_recipe();
    let palette = recipe.materials.clone();
    let mut made: BTreeMap<String, Thing> = BTreeMap::new();
    let mut merged_parts = BTreeSet::new();
    let mut files: Vec<ThingFile> = Vec::new();
    let mut file_at: BTreeMap<String, usize> = BTreeMap::new();
    let (mut merged, mut loose) = (0, 0);
    for placement in placements {
        let path = format!("things[{}]", placement.id);
        let family = kit.get(&placement.family).ok_or_else(|| {
            refused(
                &format!("{path}.family"),
                format!("the kit has no family {:?}", placement.family),
            )
        })?;
        let family = family.as_ref();
        let thing = make(&mut made, family, &placement.request, &path)?;
        match dispose(placement, &thing.meta) {
            Disposition::Merged => {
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
            disposition @ (Disposition::Instanced | Disposition::Unique) => {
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
                let digest = digest(&request, family);
                let asset = file_path(dir, family.id(), &digest);
                let thing = make(&mut made, family, &request, &path)?;
                if !file_at.contains_key(&asset) {
                    file_at.insert(asset.clone(), files.len());
                    files.push(thing_file(
                        &asset, &digest, family, &thing, &palette, &path,
                    )?);
                }
                recipe.things.push(ThingRef {
                    id: placement.id.as_str().to_owned(),
                    asset,
                    pose: placement.pose,
                    room: placement.room.clone(),
                    kind: thing.meta.kind.clone(),
                    class: thing.meta.class.clone(),
                    tags: thing.meta.tags.clone(),
                    reach: family.class().reach(),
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

/// `{dir}/{family with ':' as '-'}/{digest}.ashlar`.
fn file_path(dir: &str, family: &str, digest: &str) -> String {
    let family = family.replace(':', "-");
    let dir = dir.trim_end_matches('/');
    if dir.is_empty() {
        format!("{family}/{digest}.ashlar")
    } else {
        format!("{dir}/{family}/{digest}.ashlar")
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

/// The file of one loose thing: a building of its part alone, bound as the host binds it.
fn thing_file(
    asset: &str,
    digest: &str,
    family: &dyn Family,
    thing: &Thing,
    palette: &BTreeMap<String, ashlar::Binding>,
    path: &str,
) -> Result<ThingFile, ValidationError> {
    let mut part = thing.part.clone();
    part.id = format!("thing:{}", family.id());
    let mut builder = Building::builder(format!("{}/{digest}", family.id()));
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
    let (ladder, shadows) = family.class().ladder();
    Ok(ThingFile {
        path: asset.to_owned(),
        building,
        ladder,
        shadows,
        meta: thing.meta.clone(),
    })
}
