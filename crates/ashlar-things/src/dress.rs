//! Placing things: by rule over a furnishing, on one socket of any building, or by hand.
//!
//! All three give [`Placement`]s, and a game may [remove](Overrides::remove),
//! [replace](Overrides::replace) or [move](Overrides::moved) any of them by id before it
//! [checks](check) the list and [applies](crate::apply()) it. Nothing here makes a thing or
//! decides how it is drawn.

use std::collections::{BTreeMap, BTreeSet};

use ashlar::furnish::{FurnishRoom, Furnished, FurnishedRoom, Placed, RoomKind};
use ashlar::glam::{DVec2, DVec3};
use ashlar::{Building, Part, Pose, SocketSurface, ValidationError};

use crate::arrange::Arranged;
use serde::{Deserialize, Serialize};

use crate::arrange::{
    Around, Arrangement, arrange_around, check as check_arrangement, fits_within, plan_quad,
    quads_overlap, refused, thinned,
};
use crate::family::{Kit, ThingRequest};
use crate::id::ThingId;

/// How close in height a piece's base must be to a surface to stand on it, metres.
const ON_SURFACE: f64 = 0.02;
/// How close to a room's floor a thing stands to be on it, metres.
const ON_FLOOR: f64 = 0.05;
/// What `check` allows a thing past its socket's surface, metres.
const SURFACE_SLACK: f64 = 0.001;

/// Where a placement came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// A [`DressRule`], by its id.
    Rule(String),
    /// A [`SurfaceRequest`], by its id.
    Surface(String),
    /// [`by_hand`].
    Hand,
}

/// One thing placed, before anyone decides how it is drawn. All three kinds of placement
/// give these.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// Stable within the building.
    pub id: ThingId,
    /// The family's id, resolved from the role.
    pub family: String,
    /// What to ask the family for. A rule or a surface request folds its seed to the
    /// family's variants before packing, so this is what is drawn.
    pub request: ThingRequest,
    /// Seeds the look of an instanced placement: the draw before the fold, or the request's
    /// own seed for a thing put by hand.
    pub look: u64,
    /// Building frame.
    pub pose: Pose,
    /// The room it is in; `None` outdoors.
    pub room: Option<String>,
    /// The instance it sits on, if any.
    pub host: Option<String>,
    /// The host's socket it sits on, if any.
    pub socket: Option<String>,
    /// Where it came from.
    pub source: Source,
}

/// A rule: what a host's socket gets.
#[derive(Clone, Debug, PartialEq)]
pub struct DressRule {
    /// Unique among the rules: `shelf-books`.
    pub id: String,
    /// The catalogue item it dresses (`bookshelf`), or `*` for any with the socket.
    pub host: String,
    /// The socket, or a prefix ending in `-` for every `shelf-0`, `shelf-1` ... For an
    /// [`Arrangement::Hang`], the prefix of the host's hook sockets (`hook-` for `hook-0`),
    /// which need no surface.
    pub socket: String,
    /// Room kinds; empty is any.
    pub rooms: Vec<RoomKind>,
    /// How things sit on each socket it dresses.
    pub arrangement: Arrangement,
    /// The chance a matching socket is dressed, before `density`.
    pub chance: f64,
}

/// How full and how tidy, and the seed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dressing {
    /// `0..=1`: scales every rule's chance and every count's most.
    pub density: f64,
    /// `0..=1`: scales every jitter, skew and lean down.
    pub tidiness: f64,
    /// Seeds every stream, with each socket's path.
    pub seed: u64,
}

/// Dress a furnishing by rule: every host the rules name, every socket they name, in rule
/// order. Nothing is put on a floor. A thing must fit inside its socket's surface and under
/// its `clear`; one that does not is left out, not shrunk. A thing whose kind a surface's
/// [`holds`](SocketSurface::holds) does not list (or `any`) is left out too.
///
/// A rule at one socket draws from a stream seeded by `dressing.seed` and the path
/// `{host}/{socket}/{rule}`, where `{host}` is the host instance's id from its room on
/// (`s1-bed-1-chest-0`), so nothing at another socket changes what it places. A later rule
/// at the same socket keeps off what an earlier one put there, and every rule keeps off a
/// piece the furnishing stood on the surface (a candle on a chest).
///
/// # Errors
///
/// At `dressing`, a density or tidiness outside `0..=1`; at `rules[{id}]`, a rule id used
/// twice, a chance outside `0..=1` or an arrangement [`arrange`](crate::arrange()) refuses;
/// at `things[{id}].id`, an id that does not [check](ThingId::check).
#[allow(
    clippy::too_many_lines,
    reason = "checks the rules, then walks rule, room, host and socket in one pass"
)]
pub fn dress(
    rooms: &[FurnishRoom],
    furnished: &Furnished,
    rules: &[DressRule],
    kit: &Kit,
    dressing: &Dressing,
) -> Result<Vec<Placement>, ValidationError> {
    for (name, value) in [
        ("density", dressing.density),
        ("tidiness", dressing.tidiness),
    ] {
        if !(value.is_finite() && (0.0..=1.0).contains(&value)) {
            return Err(refused(
                &format!("dressing.{name}"),
                format!("{name} is within 0..=1, not {value}"),
            ));
        }
    }
    let mut ids = BTreeSet::new();
    for rule in rules {
        let path = format!("rules[{}]", rule.id);
        if !ids.insert(rule.id.as_str()) {
            return Err(refused(&path, "a rule id is used twice".into()));
        }
        ThingId::new(&rule.id).check(&format!("{path}.id"))?;
        if rule.host.trim().is_empty() || rule.socket.trim().is_empty() {
            return Err(refused(&path, "a rule names a host and a socket".into()));
        }
        if !(rule.chance.is_finite() && (0.0..=1.0).contains(&rule.chance)) {
            return Err(refused(
                &format!("{path}.chance"),
                format!("a chance is within 0..=1, not {}", rule.chance),
            ));
        }
        check_arrangement(&rule.arrangement, kit, &format!("{path}.arrangement"))?;
    }
    let parts: BTreeMap<&str, &Part> = furnished
        .parts
        .iter()
        .map(|part| (part.id.as_str(), part))
        .collect();
    // What earlier rules put on each (host, socket), in the surface's frame.
    let mut taken: BTreeMap<(String, String), Vec<[[f64; 2]; 4]>> = BTreeMap::new();
    let mut placements = Vec::new();
    for rule in rules {
        for room in &furnished.rooms {
            let kind = rooms
                .iter()
                .find(|r| r.id == room.id)
                .map_or_else(|| RoomKind::from_id(&room.id), |r| r.kind);
            if !rule.rooms.is_empty() && !rule.rooms.contains(&kind) {
                continue;
            }
            for placed in room
                .placed
                .iter()
                .filter(|placed| rule.host == "*" || placed.item == rule.host)
            {
                let Some(part) = parts.get(placed.part.as_str()) else {
                    continue;
                };
                if is_hang(&rule.arrangement) {
                    let hooks = hook_frames(
                        part.sockets.iter().map(|s| (s.id.as_str(), s.pose)),
                        &rule.socket,
                    );
                    if hooks.is_empty() {
                        continue;
                    }
                    let host = short_host(placed);
                    let prefix =
                        ThingId::new(format!("{host}/{}/{}", hook_stem(&rule.socket), rule.id));
                    let mut rng = prefix.stream(dressing.seed);
                    if !rng.chance(rule.chance * dressing.density) {
                        continue;
                    }
                    for (socket, item) in
                        hung(&rule.arrangement, &hooks, kit, dressing.tidiness, &mut rng)?
                    {
                        let Some(family) = kit.get(&item.role) else {
                            continue;
                        };
                        let id = ThingId::new(format!("{}#{}", prefix.as_str(), item.index));
                        id.check(&format!("things[{id}].id"))?;
                        placements.push(Placement {
                            id,
                            family: family.id().to_owned(),
                            request: item.request,
                            look: item.look,
                            pose: placed.pose.compose(item.pose),
                            room: Some(room.id.clone()),
                            host: Some(placed.instance.clone()),
                            socket: Some(socket),
                            source: Source::Rule(rule.id.clone()),
                        });
                    }
                    continue;
                }
                for socket in &part.sockets {
                    let Some(surface) = &socket.surface else {
                        continue;
                    };
                    if !socket_matches(&rule.socket, &socket.id) {
                        continue;
                    }
                    let host = short_host(placed);
                    let prefix = ThingId::new(format!("{host}/{}/{}", socket.id, rule.id));
                    let mut rng = prefix.stream(dressing.seed);
                    if !rng.chance(rule.chance * dressing.density) {
                        continue;
                    }
                    let world = placed.pose.compose(socket.pose);
                    let key = (placed.instance.clone(), socket.id.clone());
                    let mut around = Around {
                        seats: seats(part, socket.pose, &rule.arrangement),
                        taken: taken.get(&key).cloned().unwrap_or_default(),
                        hooks: Vec::new(),
                    };
                    around.taken.extend(standing_on(room, placed, world));
                    let arranged = arrange_around(
                        &thinned(&rule.arrangement, dressing.density),
                        surface,
                        &around,
                        kit,
                        dressing.tidiness,
                        &mut rng,
                    )?;
                    for item in arranged {
                        let Some(family) = kit.get(&item.role) else {
                            continue;
                        };
                        if !takes(surface, family.kind()) {
                            continue;
                        }
                        let footprint = family.footprint(&item.request);
                        taken
                            .entry(key.clone())
                            .or_default()
                            .push(plan_quad(footprint, item.pose).map(|p| p.to_array()));
                        let id = ThingId::new(format!("{}#{}", prefix.as_str(), item.index));
                        id.check(&format!("things[{id}].id"))?;
                        placements.push(Placement {
                            id,
                            family: family.id().to_owned(),
                            request: item.request,
                            look: item.look,
                            pose: world.compose(item.pose),
                            room: Some(room.id.clone()),
                            host: Some(placed.instance.clone()),
                            socket: Some(socket.id.clone()),
                            source: Source::Rule(rule.id.clone()),
                        });
                    }
                }
            }
        }
    }
    Ok(placements)
}

/// Whether an arrangement hangs things from hooks rather than standing them on a surface.
pub(crate) fn is_hang(arrangement: &Arrangement) -> bool {
    matches!(arrangement, Arrangement::Hang { .. })
}

/// The hooks among `sockets` named `{prefix}{n}`, in order of `n`, in the frame the sockets
/// are given in.
pub(crate) fn hook_frames<'a>(
    sockets: impl IntoIterator<Item = (&'a str, Pose)>,
    prefix: &str,
) -> Vec<(String, Pose)> {
    let mut found: Vec<(u32, String, Pose)> = sockets
        .into_iter()
        .filter_map(|(id, pose)| {
            let n = id.strip_prefix(prefix)?.parse::<u32>().ok()?;
            Some((n, id.to_owned(), pose))
        })
        .collect();
    found.sort_by_key(|(n, _, _)| *n);
    found.into_iter().map(|(_, id, pose)| (id, pose)).collect()
}

/// A hook prefix as it stands in an id: `peg-` is `peg`.
pub(crate) fn hook_stem(prefix: &str) -> &str {
    let stem = prefix.trim_end_matches('-');
    if stem.is_empty() { "hooks" } else { stem }
}

/// A hang arrangement over `hooks` (frames in the host's frame), each thing with the hook
/// socket it hangs from.
pub(crate) fn hung(
    arrangement: &Arrangement,
    hooks: &[(String, Pose)],
    kit: &Kit,
    tidiness: f64,
    rng: &mut crate::id::SplitMix64,
) -> Result<Vec<(String, Arranged)>, ValidationError> {
    let around = Around {
        hooks: hooks.iter().map(|(_, pose)| *pose).collect(),
        ..Around::default()
    };
    // A hung thing is not kept to a surface: this one only stands in for the host's frame.
    let frame = SocketSurface::new([1.0, 1.0]);
    let arranged = arrange_around(arrangement, &frame, &around, kit, tidiness, rng)?;
    Ok(arranged
        .into_iter()
        .filter_map(|item| {
            let point = kit.get(&item.role)?.hook(&item.request)?;
            let at = item.pose.transform_point(DVec3::from_array(point));
            let (socket, _) = hooks
                .iter()
                .find(|(_, pose)| pose.translation.distance(at) < 1e-9)?;
            Some((socket.clone(), item))
        })
        .collect())
}

/// Whether a rule's socket names this one: equal, or a prefix ending in `-` followed by
/// something.
pub(crate) fn socket_matches(rule: &str, socket: &str) -> bool {
    if rule.ends_with('-') {
        socket.len() > rule.len() && socket.starts_with(rule)
    } else {
        rule == socket
    }
}

/// Whether a surface takes a thing of this kind.
pub(crate) fn takes(surface: &SocketSurface, kind: &str) -> bool {
    surface.holds.is_empty() || surface.holds.iter().any(|tag| tag == "any" || tag == kind)
}

/// A placed piece's instance id from its room on: `furniture:s1-bed-1-chest-0` is
/// `s1-bed-1-chest-0`. The furnisher names an instance `{prefix}{room}-{item}-{n}`.
fn short_host(placed: &Placed) -> &str {
    let stem = format!("{}-{}-", placed.room, placed.item);
    placed
        .instance
        .find(&stem)
        .map_or(placed.instance.as_str(), |at| &placed.instance[at..])
}

/// The seat frames of a settings arrangement: the part's sockets named `{seat}-{n}`, in
/// order of `n`, in the frame of the surface socket at `surface` (part frame).
fn seats(part: &Part, surface: Pose, arrangement: &Arrangement) -> Vec<Pose> {
    let Arrangement::Settings { seat, .. } = arrangement else {
        return Vec::new();
    };
    let stem = format!("{seat}-");
    let mut found: Vec<(u32, Pose)> = part
        .sockets
        .iter()
        .filter_map(|socket| {
            let n = socket.id.strip_prefix(&stem)?.parse::<u32>().ok()?;
            Some((n, surface.inverse().compose(socket.pose)))
        })
        .collect();
    found.sort_by_key(|(n, _)| *n);
    found.into_iter().map(|(_, pose)| pose).collect()
}

/// The plan quads of the room's other pieces that stand on the surface at `world`, in the
/// surface's frame.
fn standing_on(room: &FurnishedRoom, host: &Placed, world: Pose) -> Vec<[[f64; 2]; 4]> {
    let to_surface = world.inverse();
    room.placed
        .iter()
        .filter(|other| other.instance != host.instance)
        .filter(|other| (other.pose.translation.y - world.translation.y).abs() < ON_SURFACE)
        .map(|other| {
            other.footprint.map(|[x, z]| {
                let p = to_surface.transform_point(DVec3::new(x, world.translation.y, z));
                [p.x, p.z]
            })
        })
        .collect()
}

/// Where a host's socket is, building frame, and its surface (`None` for a hook): on an
/// instance's part, or on a placed thing as its family makes it. `None` for a host that is
/// neither; `Some(None)` for a host without the socket.
#[allow(
    clippy::option_option,
    reason = "no host, and a host without the socket, are refused at different paths"
)]
fn host_socket(
    host: &str,
    socket: &str,
    placements: &[Placement],
    kit: &Kit,
    building: &Building,
) -> Option<Option<(Pose, Option<SocketSurface>)>> {
    if let Some(instance) = building.instance(host) {
        let found = building
            .part(&instance.part)
            .and_then(|part| part.sockets.iter().find(|s| s.id == socket))
            .map(|s| (instance.pose.compose(s.pose), s.surface.clone()));
        return Some(found);
    }
    let other = placements.iter().find(|p| p.id.as_str() == host)?;
    let Some(family) = kit.get(&other.family) else {
        return Some(None);
    };
    if let Some((_, pose, surface)) = family
        .surfaces(&other.request)
        .into_iter()
        .find(|(id, _, _)| id == socket)
    {
        return Some(Some((other.pose.compose(pose), Some(surface))));
    }
    Some(
        family
            .make(&other.request)
            .ok()
            .and_then(|thing| thing.part.sockets.into_iter().find(|s| s.id == socket))
            .map(|s| (other.pose.compose(s.pose), None)),
    )
}

/// A surface placement a game asks for: an arrangement on one socket of one instance.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceRequest {
    /// Names the request in its things' ids: `{host}/{socket}/{id}#{k}`.
    pub id: String,
    /// The instance whose part has the socket.
    pub host: String,
    /// A socket of that part with a surface, or for an [`Arrangement::Hang`] the prefix of
    /// its hook sockets.
    pub socket: String,
    /// How the things sit.
    pub arrangement: Arrangement,
    /// `0..=1`, as [`Dressing::tidiness`].
    pub tidiness: f64,
    /// Seeds the stream, with the path.
    pub seed: u64,
}

/// Place on a socket of any building, hand-authored or generated. Each thing is in the room
/// the surface stands in, if any.
///
/// # Errors
///
/// At `surface[{id}].host`, an instance the building does not have; at
/// `surface[{id}].socket`, a socket its part does not have or one with no surface; what
/// [`arrange`](crate::arrange()) refuses; an id that does not [check](ThingId::check).
#[allow(
    clippy::too_many_lines,
    reason = "a surface and a hang arm, each placing its things"
)]
pub fn on_surface(
    building: &Building,
    request: &SurfaceRequest,
    kit: &Kit,
) -> Result<Vec<Placement>, ValidationError> {
    let path = format!("surface[{}]", request.id);
    let instance = building.instance(&request.host).ok_or_else(|| {
        refused(
            &format!("{path}.host"),
            format!("the building has no instance {:?}", request.host),
        )
    })?;
    let part = building.part(&instance.part).ok_or_else(|| {
        refused(
            &format!("{path}.host"),
            "the instance's part is missing".into(),
        )
    })?;
    check_arrangement(&request.arrangement, kit, &format!("{path}.arrangement"))?;
    if is_hang(&request.arrangement) {
        let hooks = hook_frames(
            part.sockets.iter().map(|s| (s.id.as_str(), s.pose)),
            &request.socket,
        );
        if hooks.is_empty() {
            return Err(refused(
                &format!("{path}.socket"),
                format!("the part has no hooks named {:?}{{n}}", request.socket),
            ));
        }
        let prefix = ThingId::new(format!(
            "{}/{}/{}",
            request.host,
            hook_stem(&request.socket),
            request.id
        ));
        let mut rng = prefix.stream(request.seed);
        let mut placements = Vec::new();
        for (socket, item) in hung(
            &request.arrangement,
            &hooks,
            kit,
            request.tidiness,
            &mut rng,
        )? {
            let Some(family) = kit.get(&item.role) else {
                continue;
            };
            let pose = instance.pose.compose(item.pose);
            let id = ThingId::new(format!("{}#{}", prefix.as_str(), item.index));
            id.check(&format!("things[{id}].id"))?;
            placements.push(Placement {
                id,
                family: family.id().to_owned(),
                request: item.request,
                look: item.look,
                pose,
                room: building
                    .room_at(pose.translation)
                    .map(|room| room.id.clone()),
                host: Some(request.host.clone()),
                socket: Some(socket),
                source: Source::Surface(request.id.clone()),
            });
        }
        return Ok(placements);
    }
    let Some((socket, surface)) = part
        .sockets
        .iter()
        .find(|socket| socket.id == request.socket)
        .and_then(|socket| socket.surface.as_ref().map(|surface| (socket, surface)))
    else {
        return Err(refused(
            &format!("{path}.socket"),
            format!("the part has no socket {:?} with a surface", request.socket),
        ));
    };
    let prefix = ThingId::new(format!(
        "{}/{}/{}",
        request.host, request.socket, request.id
    ));
    let mut rng = prefix.stream(request.seed);
    let world = instance.pose.compose(socket.pose);
    let around = Around {
        seats: seats(part, socket.pose, &request.arrangement),
        taken: Vec::new(),
        hooks: Vec::new(),
    };
    let arranged = arrange_around(
        &request.arrangement,
        surface,
        &around,
        kit,
        request.tidiness,
        &mut rng,
    )?;
    let room = building
        .room_at(world.transform_point(DVec3::new(0.0, 0.01, 0.0)))
        .map(|room| room.id.clone());
    let mut placements = Vec::new();
    for item in arranged {
        let Some(family) = kit.get(&item.role) else {
            continue;
        };
        if !takes(surface, family.kind()) {
            continue;
        }
        let id = ThingId::new(format!("{}#{}", prefix.as_str(), item.index));
        id.check(&format!("things[{id}].id"))?;
        placements.push(Placement {
            id,
            family: family.id().to_owned(),
            request: item.request,
            look: item.look,
            pose: world.compose(item.pose),
            room: room.clone(),
            host: Some(request.host.clone()),
            socket: Some(request.socket.clone()),
            source: Source::Surface(request.id.clone()),
        });
    }
    Ok(placements)
}

/// A thing put exactly where the game says.
#[must_use]
pub fn by_hand(
    id: &str,
    family: &str,
    request: ThingRequest,
    pose: Pose,
    room: Option<&str>,
) -> Placement {
    Placement {
        id: ThingId::new(id),
        family: family.to_owned(),
        look: request.seed,
        request,
        pose,
        room: room.map(str::to_owned),
        host: None,
        socket: None,
        source: Source::Hand,
    }
}

/// What a game does to any one placement before `apply`.
///
/// `Vec` has an inherent `remove` of its own, so for a list call this one as
/// `Overrides::remove(&mut placements, &id)`.
pub trait Overrides {
    /// Take the placement with this id out, if there is one.
    fn remove(&mut self, id: &ThingId) -> Option<Placement>;
    /// Put `with` where the placement with this id was.
    ///
    /// # Errors
    ///
    /// At `things[{id}]`, no placement with this id, or `with` taking an id another
    /// placement already has.
    fn replace(&mut self, id: &ThingId, with: Placement) -> Result<(), ValidationError>;
    /// Stand the placement with this id somewhere else, building frame.
    ///
    /// # Errors
    ///
    /// At `things[{id}]`, no placement with this id.
    fn moved(&mut self, id: &ThingId, pose: Pose) -> Result<(), ValidationError>;
}

fn missing(id: &ThingId) -> ValidationError {
    refused(
        &format!("things[{id}]"),
        "there is no thing with this id".into(),
    )
}

impl Overrides for Vec<Placement> {
    fn remove(&mut self, id: &ThingId) -> Option<Placement> {
        let at = self.iter().position(|placement| &placement.id == id)?;
        Some(Vec::remove(self, at))
    }

    fn replace(&mut self, id: &ThingId, with: Placement) -> Result<(), ValidationError> {
        let at = self
            .iter()
            .position(|placement| &placement.id == id)
            .ok_or_else(|| missing(id))?;
        if self
            .iter()
            .enumerate()
            .any(|(k, other)| k != at && other.id == with.id)
        {
            return Err(refused(
                &format!("things[{}]", with.id),
                "another thing already has this id".into(),
            ));
        }
        self[at] = with;
        Ok(())
    }

    fn moved(&mut self, id: &ThingId, pose: Pose) -> Result<(), ValidationError> {
        let placement = self
            .iter_mut()
            .find(|placement| &placement.id == id)
            .ok_or_else(|| missing(id))?;
        placement.pose = pose;
        Ok(())
    }
}

/// Refuse what a placement list must not do: two ids alike (`things[{id}]`), a family the
/// kit lacks, a thing standing on a room's floor inside a keep-out quad of its
/// `FurnishedRoom` (door approach, swing or band), outside its host socket's surface, or
/// off its host's hook.
///
/// `building` is the building the things go in, its furniture placed, so a host socket is
/// found by instance and part. A host that is no instance may be another placement's id: a
/// crock on a shelf the wall rules hung. Its socket is found through that placement's
/// family, [`Family::surfaces`](crate::Family::surfaces) for a surface and the made part's
/// sockets for a hook, at its pose. A hung thing is held to have its
/// [`Family::hook`](crate::Family::hook) point on the hook's origin within 1 mm. `rooms` are
/// the furnishing's rooms, for their keep-out quads (empty for a building nobody furnished);
/// the keep-out check holds for every placement on a floor, whatever made it.
///
/// # Errors
///
/// At `things[{id}].id`, a malformed or repeated id; `.family`, a family the kit lacks;
/// `.request`, a state or wear the family refuses; `.host` or `.socket`, a host or socket
/// the building and the list do not have, a thing outside its socket's surface or over its
/// headroom (1 mm slack), or one off its hook; `.pose`, a thing on a room's floor in a
/// kept-out quad.
#[allow(
    clippy::too_many_lines,
    reason = "checks every placement on its host, its hook and its floor"
)]
pub fn check(
    placements: &[Placement],
    kit: &Kit,
    building: &Building,
    rooms: &[FurnishedRoom],
) -> Result<(), ValidationError> {
    let mut ids = BTreeSet::new();
    for placement in placements {
        let path = format!("things[{}]", placement.id);
        placement.id.check(&format!("{path}.id"))?;
        if !ids.insert(&placement.id) {
            return Err(refused(
                &format!("{path}.id"),
                "two things have this id".into(),
            ));
        }
        let family = kit.get(&placement.family).ok_or_else(|| {
            refused(
                &format!("{path}.family"),
                format!("the kit has no family {:?}", placement.family),
            )
        })?;
        placement
            .request
            .check_states(family.states(), &format!("{path}.request"))?;
        let footprint = family.footprint(&placement.request);
        match (&placement.host, &placement.socket) {
            (Some(host), Some(socket)) => {
                let Some(found) = host_socket(host, socket, placements, kit, building) else {
                    return Err(refused(
                        &format!("{path}.host"),
                        format!("the building has no instance or thing {host:?}"),
                    ));
                };
                match found {
                    None => {
                        return Err(refused(
                            &format!("{path}.socket"),
                            format!("the host has no socket {socket:?} with a surface or a hook"),
                        ));
                    }
                    Some((world, Some(surface))) => {
                        let local = world.inverse().compose(placement.pose);
                        if !fits_within(footprint, local, &surface, SURFACE_SLACK) {
                            return Err(refused(
                                &format!("{path}.socket"),
                                format!(
                                    "the thing stands outside the surface of {host}'s socket \
                                     {socket} or over its headroom"
                                ),
                            ));
                        }
                    }
                    Some((world, None)) => {
                        let hangs = family.hook(&placement.request).is_some_and(|point| {
                            placement
                                .pose
                                .transform_point(DVec3::from_array(point))
                                .distance(world.translation)
                                <= SURFACE_SLACK
                        });
                        if !hangs {
                            return Err(refused(
                                &format!("{path}.socket"),
                                format!("the thing does not hang from {host}'s hook {socket}"),
                            ));
                        }
                    }
                }
            }
            (None, None) => {}
            _ => {
                return Err(refused(
                    &format!("{path}.host"),
                    "a thing on a host names both the host and its socket".into(),
                ));
            }
        }
        let Some(room_id) = &placement.room else {
            continue;
        };
        let Some(room) = rooms.iter().find(|room| &room.id == room_id) else {
            continue;
        };
        let floor = building
            .rooms()
            .iter()
            .find(|declared| &declared.id == room_id)
            .map(|declared| declared.pose.translation.y)
            .or_else(|| room.approach.first().map(|a| a[1]));
        let Some(floor) = floor else {
            continue;
        };
        if (placement.pose.translation.y - floor).abs() > ON_FLOOR {
            continue;
        }
        let quad = plan_quad(footprint, placement.pose);
        for (k, keep_out) in room.keep_out.iter().enumerate() {
            if quads_overlap(&quad, &keep_out.map(DVec2::from_array)) {
                return Err(refused(
                    &format!("{path}.pose"),
                    format!(
                        "the thing stands on the floor of {room_id} in kept-out quad {k}: a door's \
                         approach, a leaf's swing or the way between two doors"
                    ),
                ));
            }
        }
    }
    Ok(())
}
