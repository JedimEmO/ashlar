//! The rock a world stands round each sheer fall of its rivers.
//!
//! [`RiverSpline::fall_rocks`] says where rock belongs at a waterfall and
//! how big; this module makes the rocks and poses them. A world needs to say
//! nothing: every river with a sheer fall gets the four archetypes below in
//! the material its [`RiverSpline::fall_rock`] names, or its bed's, with the
//! loose stone in the one its [`RiverSpline::fall_stone`] names. A world
//! that registers an archetype under one of the keys has its own rock stood
//! there in place of the library's.

use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::prop::Prop;
use ashlar::{Pose, world::PlacedWorldAsset};
use ashlar_organic::RockSpec;
use ashlar_terrain::{FallRock, FallRockKind, RiverSpline};

use crate::{WorldPropArchetype, WorldSpec};

/// The bedded face behind a sheet.
pub const FALL_LEDGE: &str = "fall-ledge";
/// A crag of the cliff beside a plunge pool.
pub const FALL_CRAG: &str = "fall-crag";
/// A shoulder of rock at an end of a lip.
pub const FALL_OUTCROP: &str = "fall-outcrop";
/// A stone in a lip and a block at a foot.
pub const FALL_BLOCK: &str = "fall-block";
/// A heap of scree against the foot of a cliff.
pub const FALL_SCREE: &str = "fall-scree";

/// The materials the world's falls are dressed in, in the order its rivers
/// name them, each once.
fn materials(spec: &WorldSpec) -> Vec<&str> {
    let mut found: Vec<&str> = Vec::new();
    for river in &spec.rivers {
        if !river.bare_falls && river.falls.iter().any(|fall| fall.sheer) {
            let material = river.fall_rock.as_deref().unwrap_or(&river.bed_material);
            if !found.contains(&material) {
                found.push(material);
            }
        }
    }
    found
}

/// The material of the loose stone that goes with the rock `material`: what
/// the first river dressed in that rock names, or the rock itself.
fn stone<'a>(spec: &'a WorldSpec, material: &'a str) -> &'a str {
    spec.rivers
        .iter()
        .find(|river| river.fall_rock.as_deref().unwrap_or(&river.bed_material) == material)
        .and_then(|river| river.fall_stone.as_deref())
        .unwrap_or(material)
}

/// The archetype key of `kind` in the `nth` material: the plain key for the
/// first, and a number after it for the others.
fn key(kind: FallRockKind, nth: usize) -> String {
    let plain = match kind {
        FallRockKind::Ledge => FALL_LEDGE,
        FallRockKind::Crag => FALL_CRAG,
        FallRockKind::Outcrop => FALL_OUTCROP,
        FallRockKind::Lip | FallRockKind::Block => FALL_BLOCK,
        FallRockKind::Scree => FALL_SCREE,
    };
    if nth == 0 {
        plain.to_owned()
    } else {
        format!("{plain}-{nth}")
    }
}

/// The archetypes the world's falls need and the world has not registered
/// itself.
pub(crate) fn archetypes(spec: &WorldSpec) -> Vec<WorldPropArchetype> {
    let mut made = Vec::new();
    for (nth, material) in materials(spec).into_iter().enumerate() {
        let rocks = [
            (
                FallRockKind::Ledge,
                RockSpec::cliff("fall:ledge", 3_301).with_dimensions([6.0, 4.4, 2.4]),
            ),
            (
                FallRockKind::Crag,
                RockSpec::cliff("fall:crag", 3_307).with_dimensions([5.0, 6.2, 3.2]),
            ),
            (
                FallRockKind::Outcrop,
                RockSpec::boulder("fall:outcrop", 3_313).with_dimensions([3.3, 2.2, 2.1]),
            ),
            (
                FallRockKind::Block,
                RockSpec::boulder("fall:block", 3_319).with_dimensions([1.6, 0.8, 1.05]),
            ),
            (
                FallRockKind::Scree,
                RockSpec::talus("fall:scree", 3_323).with_dimensions([3.0, 1.4, 2.4]),
            ),
        ];
        for (kind, mut rock) in rocks {
            // Bedded and broken: a fall cuts back along its beds, so its
            // rock stands in steps.
            rock.strata_strength = 1.0;
            rock.strata_frequency *= 2.2;
            rock.fracture_strength = 1.0;
            rock.roughness_amplitude = 0.2;
            let key = key(kind, nth);
            if spec.archetypes.iter().any(|known| known.key == key) {
                continue;
            }
            if nth > 0 {
                rock.id = format!("{}-{nth}", rock.id);
            }
            let material = if matches!(kind, FallRockKind::Block | FallRockKind::Scree) {
                stone(spec, material)
            } else {
                material
            };
            made.push(WorldPropArchetype::rock(key, rock.with_material(material)));
        }
    }
    made
}

/// The box a prop's nearest level fills, in its own space.
fn bounds(prop: &Prop) -> (DVec3, DVec3) {
    let mut low = DVec3::splat(f64::INFINITY);
    let mut high = DVec3::splat(f64::NEG_INFINITY);
    for at in prop.levels.first().into_iter().flat_map(|level| {
        level
            .pieces
            .iter()
            .flat_map(|piece| piece.mesh.positions.iter())
    }) {
        low = low.min(*at);
        high = high.max(*at);
    }
    if low.x > high.x {
        return (DVec3::ZERO, DVec3::ONE);
    }
    (low, high)
}

/// How far `prop`, placed at `pose` and `scale`, hangs over `surface`: the
/// most its underside stands above the surface under it, within `share` of
/// its footprint, and a hand more. `surface` answers a height at a world
/// `[x, z]`: the ground, or the water where that is higher. Negative when
/// that much of the prop is in the surface everywhere, and zero for a prop
/// with no face that looks down within the share.
///
/// The rim is left out because a boulder is widest above its foot, and an
/// overhang there is a boulder's and not a fault: 0.6 of the footprint on
/// ground, and 0.85 in water, which lies level under a rim and shows it.
#[must_use]
pub fn hang(
    prop: &Prop,
    pose: &Pose,
    scale: f64,
    share: f64,
    surface: impl Fn(DVec2) -> f64,
) -> f64 {
    let (low, high) = bounds(prop);
    let place = |at: DVec3| pose.rotation * (at * scale) + pose.translation;
    // The footprint's middle and half its size, in the world.
    let (mut min, mut max) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
    for corner in 0..8_u8 {
        let pick = |bit: u8, low: f64, high: f64| if corner >> bit & 1 == 0 { low } else { high };
        let at = place(DVec3::new(
            pick(0, low.x, high.x),
            pick(1, low.y, high.y),
            pick(2, low.z, high.z),
        ));
        min = min.min(DVec2::new(at.x, at.z));
        max = max.max(DVec2::new(at.x, at.z));
    }
    let centre = (min + max) * 0.5;
    let reach = ((max - min) * 0.5).max(DVec2::splat(1e-6));
    let step = (reach.max_element() / 10.0).max(0.03);
    // The underside is the lowest face over each cell of the footprint: a
    // rough rock has faces that look down on its top as well.
    let cell = step * 1.6;
    let mut under: std::collections::BTreeMap<[i64; 2], DVec3> = std::collections::BTreeMap::new();
    for piece in prop
        .levels
        .first()
        .into_iter()
        .flat_map(|level| &level.pieces)
    {
        for corners in piece.mesh.indices.as_chunks::<3>().0 {
            let [first, second, third] =
                corners.map(|corner| place(piece.mesh.positions[corner as usize]));
            // Only what faces down is an underside.
            if (second - first).cross(third - first).y >= 0.0 {
                continue;
            }
            let longest = (second - first)
                .length()
                .max((third - first).length())
                .max((third - second).length());
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a small positive count of samples along an edge"
            )]
            let rungs = ((longest / step).ceil() as u32).clamp(1, 24);
            for i in 0..=rungs {
                for k in 0..=rungs - i {
                    let (along, across) = (
                        f64::from(i) / f64::from(rungs),
                        f64::from(k) / f64::from(rungs),
                    );
                    let at = first + (second - first) * along + (third - first) * across;
                    let xz = DVec2::new(at.x, at.z);
                    if ((xz - centre) / reach).length() > share {
                        continue;
                    }
                    #[expect(clippy::cast_possible_truncation, reason = "a cell of the footprint")]
                    let key = [
                        ((xz.x - centre.x) / cell).round() as i64,
                        ((xz.y - centre.y) / cell).round() as i64,
                    ];
                    let lowest = under.entry(key).or_insert(at);
                    if at.y < lowest.y {
                        *lowest = at;
                    }
                }
            }
        }
    }
    // A prop with no underside within the share, a card that faces up or a
    // prop with no mesh, hangs over nothing.
    if under.is_empty() {
        return 0.0;
    }
    under
        .values()
        .map(|at| at.y - surface(DVec2::new(at.x, at.z)))
        .fold(f64::MIN, f64::max)
        + 0.08
}

/// The ground a rock whose middle stands at height `floor` is measured
/// against: the ground itself, but nowhere more than 0.6 m under the
/// rock's middle. Past a brink the ground is the pool's, and a rock on the
/// brink overhangs it without floating.
pub fn stood_on(floor: f64, ground: impl Fn(DVec2) -> f64) -> impl Fn(DVec2) -> f64 {
    move |at| {
        let here = ground(at);
        if here < floor - 0.6 { f64::MAX } else { here }
    }
}

/// Where `rock` stands, as a placement of `prop`: `ground` answers the
/// terrain's height at a world `[x, z]`.
fn place(
    id: String,
    asset: &str,
    rock: &FallRock,
    prop: &Prop,
    ground: impl Fn(DVec2) -> f64,
    wet: impl Fn(DVec2) -> f64,
) -> PlacedWorldAsset {
    let (low, high) = bounds(prop);
    let extent = (high - low).max(DVec3::splat(1e-3));
    let facing = DVec2::from(rock.facing).try_normalize().unwrap_or(DVec2::Y);
    let at = DVec2::from(rock.xz);
    let faced = matches!(rock.kind, FallRockKind::Ledge | FallRockKind::Crag);
    let lip = rock.kind == FallRockKind::Lip;
    // A crag's own face looks down -Z.
    let yaw = (-facing.x).atan2(-facing.y);
    let width = if faced {
        extent.x
    } else {
        f64::midpoint(extent.x, extent.z)
    };
    // No rock stands square: a stone lies over on a side by up to a
    // quarter turn's third, and a face leans back into its cliff. The lean
    // is the stone's own, by where it stands.
    let chance = |salt: f64| {
        ((rock.xz[0] * 12.9898 + rock.xz[1] * 78.233 + salt).sin() * 43_758.545).rem_euclid(1.0)
    };
    let lean = if faced {
        DQuat::from_rotation_x(0.10 + 0.14 * chance(1.0))
            * DQuat::from_rotation_z(0.2 * (chance(2.0) - 0.5))
    } else if lip {
        DQuat::from_rotation_x(0.3 * (chance(1.0) - 0.5))
    } else {
        DQuat::from_rotation_x(0.9 * (chance(1.0) - 0.5))
            * DQuat::from_rotation_z(0.9 * (chance(2.0) - 0.5))
    };
    let rotation = DQuat::from_rotation_y(yaw) * lean;
    let floor = ground(at);
    let mut scale = rock.size / width;
    if faced || lip {
        // A face reaches from its top to under the ground at its foot, and
        // a stone in the lip from its top to the sill.
        let reach = (rock.top - floor + if lip { 0.1 } else { 0.4 }) / extent.y;
        // A stone is not made half as wide again to reach the sill: it
        // hangs a hand short of it under the water, where nothing shows.
        scale = scale.max(if lip { reach.min(1.3 * scale) } else { reach });
    }
    // The point of the prop that stands on `xz`: the foot of a face, the
    // middle of a stone.
    let anchor = DVec3::new(
        f64::midpoint(low.x, high.x),
        0.0,
        if faced {
            low.z
        } else {
            f64::midpoint(low.z, high.z)
        },
    );
    let stand = |scale: f64| {
        let turned = rotation * (anchor * scale);
        let mut y = rock.top - high.y * scale;
        if !faced && !lip {
            // A stone is never left hanging, and none shows the flat it would
            // stand on: more than a third of it is in the ground.
            y = y.min(floor - 0.38 * extent.y * scale - low.y * scale);
        }
        Pose {
            translation: DVec3::new(at.x - turned.x, y, at.y - turned.z),
            rotation,
        }
    };
    let mut pose = stand(scale);
    if lip {
        // A stone in the lip is bedrock the water parts round. It stands in
        // the water of the sill as a stone in the river does, raised or
        // lowered until that water closes round it, and then down by up to
        // a hand and a half until the middle half of its underside is in the
        // sill's bed: the sheet parts at the stone, so from the pool one
        // looks straight under it, and a stone seated by the water alone
        // showed a dark hollow there. A slab so seated may be all but
        // drowned, so it is grown, an eighth at a time and to no more than
        // half as large again, until a hand and a half of it stands out of
        // the water.
        let level = wet(at);
        let mut grown = 0;
        loop {
            pose = stand(scale);
            pose.translation.y -= hang(prop, &pose, scale, 0.85, |_| level);
            pose.translation.y -=
                hang(prop, &pose, scale, 0.5, stood_on(floor, &ground)).clamp(0.0, 0.18);
            let out = (0..8_u8)
                .map(|corner| {
                    let pick = |bit: u8, low: f64, high: f64| {
                        if corner >> bit & 1 == 0 { low } else { high }
                    };
                    let at = DVec3::new(
                        pick(0, low.x, high.x),
                        pick(1, low.y, high.y),
                        pick(2, low.z, high.z),
                    );
                    (pose.rotation * (at * scale) + pose.translation).y
                })
                .fold(f64::MIN, f64::max)
                - level;
            if out >= 0.24 || grown == 4 {
                break;
            }
            grown += 1;
            scale *= 1.125;
        }
    } else if !faced {
        // No stone hangs over the ground it lies on, or over the water on
        // it. One on a brink is measured against what it stands on and not
        // the drop beside it, which it may overhang.
        pose.translation.y -= hang(prop, &pose, scale, 0.6, stood_on(wet(at), &wet)).max(0.0);
    }
    PlacedWorldAsset::from_pose(id, asset, pose, scale)
        .with_wet(rock.wet)
        // No two rocks of a cliff are one grey. Each is lighter or darker by
        // where it stands, a little warmer or cooler, and more or less grimed
        // in its cracks; one that stands low by the water is darker and
        // greener, as rock is where it is never dry.
        .with_look(
            {
                let low = (1.0 - (rock.top - floor) / 2.5).clamp(0.0, 1.0);
                let shade = 0.76 + 0.5 * chance(3.0) - 0.14 * low;
                let warm = 0.16 * (chance(4.0) - 0.5);
                [
                    shade + warm - 0.04 * low,
                    shade + 0.03 * low,
                    shade - warm - 0.05 * low,
                ]
            },
            -0.3 + 0.9 * chance(5.0),
        )
}

/// Every rock of every sheer fall of the world's rivers, as placements with
/// the world `[x, z]` each is filed under. `prop` answers an archetype's
/// prop by its key and `ground` the terrain's height.
pub(crate) fn placements<'a>(
    spec: &WorldSpec,
    prop: impl Fn(&str) -> Option<&'a Prop>,
    ground: impl Fn(DVec2) -> f64,
    wet: impl Fn(DVec2) -> f64,
) -> Vec<([f64; 2], PlacedWorldAsset)> {
    let known = materials(spec);
    let mut placed = Vec::new();
    for (r, river) in spec.rivers.iter().enumerate() {
        let rocks = RiverSpline::fall_rocks(river);
        if rocks.is_empty() {
            continue;
        }
        let material = river.fall_rock.as_deref().unwrap_or(&river.bed_material);
        let nth = known.iter().position(|m| *m == material).unwrap_or(0);
        for (k, rock) in rocks.iter().enumerate() {
            let key = key(rock.kind, nth);
            let Some(prop) = prop(&key) else {
                continue;
            };
            placed.push((
                rock.xz,
                place(
                    format!("fall-rock-{r}-{k}"),
                    &key,
                    rock,
                    prop,
                    &ground,
                    &wet,
                ),
            ));
        }
    }
    placed
}
