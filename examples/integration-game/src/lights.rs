//! Light indoors: a lamp in every room near the camera, and the camera's
//! exposure opening up when it steps inside.
//!
//! The sun's shadow and the sky's fill stop at a building's walls, so a room
//! seen through its window, or stood in, is lit by its own lamp or not at
//! all. Every spawned structure root that is not a far spawn gets one
//! [`PointLight`] per room of its [`AshlarSpaces`], hung just under the shade
//! of the room's pendant ([`light_point`]). The lights are cheap to have and costly to
//! draw, so each frame only the nearest [`RoomLights::max`] within
//! [`RoomLights::reach`] of the camera are drawn, and only the room the
//! camera stands in casts shadows, on a desktop. A lamp without a shadow
//! lights through walls and floors, so while the camera is in a house the
//! lamps on its other storeys are off, but for the stair's. A lamp's power follows the
//! sun: a warm 100,000 lm at night, when a room should glow through its
//! windows, and a whiter 25,000 lm by day.
//!
//! A sunlit facade takes 3,200 to 14,000 lux and a room under its lamp a few
//! hundred, so one exposure for both leaves a room near black. While the
//! camera is inside a room the exposure eases down by [`INDOOR_DAY_EV`] by
//! day and [`INDOOR_NIGHT_EV`] by night, as an eye adapts on stepping in, and
//! back up on stepping out.
//!
//! The lights live here, not in `ashlar-bevy`: what a room's lamp looks like
//! and how many a frame can afford are a game's choices. Copy or replace the
//! module; nothing else in the slice depends on it.
use ashlar_bevy::{
    ashlar::{
        Room,
        furnish::{LAMP_DROP, lamp_point},
    },
    prelude::{AshlarSpaces, AshlarSpawnBeyond},
};
use bevy::{camera::Exposure, prelude::*};

use crate::{Profile, SliceCamera, colliders::Player, sky::DayCycle, sky::sun_elevation};

/// How many room lights a frame draws, how far away, and whether the room the
/// camera stands in casts shadows.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct RoomLights {
    /// The most lights drawn at once.
    pub max: usize,
    /// Metres from the camera to a room's box past which its light is off.
    /// The far pane's glow starts here, so a window lit by a real light hands
    /// over to a glowing one.
    pub reach: f32,
    /// Whether the room the camera stands in casts shadows.
    pub shadows: bool,
}

impl RoomLights {
    /// Sixteen to 40 m with the camera's room shadowed on a desktop; eight to
    /// 40 m with no shadows under WebGL2, which draws each light into every
    /// fragment it reaches with no clustering to spare it.
    #[must_use]
    pub fn for_profile(profile: Profile) -> Self {
        match profile {
            Profile::Desktop => Self {
                max: 16,
                reach: 40.0,
                shadows: true,
            },
            Profile::WebGl2 => Self {
                max: 8,
                reach: 40.0,
                shadows: false,
            },
        }
    }
}

/// Bevy's default exposure, which the slice draws outdoors with.
pub const OUTDOOR_EV: f32 = Exposure::EV100_BLENDER;
/// How far the exposure opens indoors by day, in stops.
pub const INDOOR_DAY_EV: f32 = 1.5;
/// How far it opens indoors by night, when the outside is dark too.
pub const INDOOR_NIGHT_EV: f32 = 0.5;
/// The exposure's time constant, seconds.
pub const ADAPT_SECONDS: f32 = 0.5;
/// How far inside a room the camera must be to count as in it, and how far
/// out to count as out again, so standing in a doorway does not flicker.
pub const HYSTERESIS: f32 = 0.1;
/// A lamp's power by day and by night, lumens. By day the sun through the
/// windows and the indoor exposure do most of the work, and a brighter lamp
/// blows out the walls near it; by night the lamp is all a room has, and it
/// must outshine a moonlit facade to read as lit through the glass.
pub const LUMENS: [f32; 2] = [25_000.0, 100_000.0];
/// A lamp's colour by day and by night, linear RGB.
pub const COLOURS: [[f32; 3]; 2] = [[1.0, 0.84, 0.66], [1.0, 0.70, 0.42]];

/// One room's lamp, a child of its structure's root.
#[derive(Component, Clone, Debug)]
pub struct RoomLight {
    /// The root it hangs under.
    pub root: Entity,
    /// The room, in the root's frame.
    pub room: Room,
}

/// Whether the camera is inside a room now, with hysteresis.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Indoors(pub bool);

/// Registers the room lights for the [`Profile`] in the app, and the indoor
/// exposure.
pub fn plugin(app: &mut App) {
    let profile = app
        .world()
        .get_resource::<Profile>()
        .copied()
        .unwrap_or(Profile::Desktop);
    app.insert_resource(RoomLights::for_profile(profile))
        .init_resource::<Indoors>()
        .add_systems(
            PostUpdate,
            (hang_lights, (rank_lights, adapt_exposure))
                .chain()
                .after(TransformSystems::Propagate),
        );
}

/// How far under the pendant's bulb its light hangs, metres: a quarter metre
/// under the rim of its shade, so the shade shadows only a patch of ceiling
/// over it, about 1.5 m across in a 2.7 m room, and not the room's walls.
pub const UNDER_SHADE: f64 = 0.55;

/// Where a room's light hangs, in its building's frame: under the pendant at
/// [`lamp_point`], by [`UNDER_SHADE`].
#[must_use]
pub fn light_point(room: &Room) -> Vec3 {
    (lamp_point(room) - ashlar_bevy::ashlar::glam::DVec3::Y * UNDER_SHADE).as_vec3()
}

/// How far a room's lamp reaches: 1.4 times the way from where it hangs to
/// the room's far corner, and 0.5 m more, kept between 4 and 8 m.
///
/// Bevy fades a light out toward its range, by `(1 - (d / range)^4)^2`, so
/// a range that only just reaches the corners leaves the far walls at a third
/// of the light they should have. At 1.4 times they keep about four fifths.
#[must_use]
pub fn range(room: &Room) -> f32 {
    let [x, y, z] = room.size;
    let half_diagonal = (x * x + z * z).sqrt() * 0.5;
    let drop = y - LAMP_DROP + UNDER_SHADE;
    #[expect(clippy::cast_possible_truncation, reason = "metres")]
    let range = (1.4 * (half_diagonal * half_diagonal + drop * drop).sqrt() + 0.5) as f32;
    range.clamp(4.0, 8.0)
}

/// Hang a lamp in every room of each root that has just spawned near. A root
/// that spawns again (a reload) loses its old lamps first.
pub fn hang_lights(
    mut commands: Commands,
    roots: Query<
        (Entity, &AshlarSpaces, Option<&Children>),
        (Added<AshlarSpaces>, Without<AshlarSpawnBeyond>),
    >,
    lights: Query<(), With<RoomLight>>,
) {
    for (root, spaces, children) in &roots {
        for child in children.into_iter().flatten() {
            if lights.contains(*child) {
                commands.entity(*child).despawn();
            }
        }
        for room in &spaces.rooms {
            let at = light_point(room);
            commands.spawn((
                Name::new(format!("lamp {}", room.id)),
                RoomLight {
                    root,
                    room: room.clone(),
                },
                PointLight {
                    intensity: LUMENS[0],
                    range: range(room),
                    radius: 0.05,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_translation(at),
                Visibility::Hidden,
                ChildOf(root),
            ));
        }
    }
}

/// `point`, in the world, in `room`'s own frame under a root placed at
/// `placed`.
fn local(placed: &GlobalTransform, room: &Room, point: Vec3) -> Vec3 {
    let in_root = placed.affine().inverse().transform_point3(point);
    room.pose
        .inverse()
        .transform_point(in_root.as_dvec3())
        .as_vec3()
}

/// Metres from `p`, in a room's own frame, to the room's box: zero inside.
fn to_box(room: &Room, p: Vec3) -> f32 {
    let size = Vec3::from_array(room.size.map(|s| {
        #[expect(clippy::cast_possible_truncation, reason = "metres")]
        let s = s as f32;
        s
    }));
    (Vec3::ZERO - p).max(p - size).max(Vec3::ZERO).length()
}

/// Whether `p`, in a room's own frame, is inside the room by `margin` (out
/// by `-margin` when it is negative): within its height, and inside its
/// outline when it has one, its box when not.
#[must_use]
pub fn inside(room: &Room, p: Vec3, margin: f32) -> bool {
    let size = room.size.map(|s| {
        #[expect(clippy::cast_possible_truncation, reason = "metres")]
        let s = s as f32;
        s
    });
    if p.y < margin || p.y > size[1] - margin {
        return false;
    }
    if room.outline.len() < 3 {
        return p.x >= margin
            && p.x <= size[0] - margin
            && p.z >= margin
            && p.z <= size[2] - margin;
    }
    let ring: Vec<Vec2> = room
        .outline
        .iter()
        .map(|&[x, z]| {
            #[expect(clippy::cast_possible_truncation, reason = "metres")]
            let point = Vec2::new(x as f32, z as f32);
            point
        })
        .collect();
    let q = Vec2::new(p.x, p.z);
    let mut odd = false;
    let mut edge = f32::INFINITY;
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        if (a.y > q.y) != (b.y > q.y) && q.x < a.x + (b.x - a.x) * (q.y - a.y) / (b.y - a.y) {
            odd = !odd;
        }
        let ab = b - *a;
        let t = ((q - *a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
        edge = edge.min(q.distance(*a + ab * t));
    }
    if margin >= 0.0 {
        odd && edge >= margin
    } else {
        odd || edge <= -margin
    }
}

/// The night factor: 0 by day, 1 once the sun is 0.1 rad under the horizon.
#[must_use]
pub fn night(hour: f32) -> f32 {
    ((0.05 - sun_elevation(hour)) / 0.15).clamp(0.0, 1.0)
}

/// Turn on the nearest lamps within reach, set their power for the hour, and
/// give the camera's room its shadow.
pub fn rank_lights(
    budget: Res<RoomLights>,
    day: Option<Res<DayCycle>>,
    cameras: Query<&GlobalTransform, With<SliceCamera>>,
    roots: Query<&GlobalTransform>,
    mut lights: Query<(&RoomLight, &mut PointLight, &mut Visibility)>,
) {
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let dark = night(day.map_or(12.0, |day| day.hour));
    let lumens = LUMENS[0] + (LUMENS[1] - LUMENS[0]) * dark;
    let [red, green, blue] =
        std::array::from_fn(|k| COLOURS[0][k] + (COLOURS[1][k] - COLOURS[0][k]) * dark);
    let colour = Color::linear_rgb(red, green, blue);

    let mut ranked: Vec<(f32, bool, Entity, f64, bool)> = Vec::new();
    for (light, ..) in &lights {
        let Ok(root) = roots.get(light.root) else {
            ranked.push((f32::INFINITY, false, light.root, 0.0, false));
            continue;
        };
        let p = local(root, &light.room, eye);
        ranked.push((
            to_box(&light.room, p),
            inside(&light.room, p, 0.0),
            light.root,
            light.room.pose.translation.y,
            light.room.id.contains("stair"),
        ));
    }
    let mut order: Vec<usize> = (0..ranked.len()).collect();
    order.sort_by(|&a, &b| ranked[a].0.total_cmp(&ranked[b].0));
    // The camera's room, if it is in one: the nearest it is inside.
    let within = order.iter().copied().find(|&index| ranked[index].1);
    // A lamp has no shadow but the camera's, so it lights through floors and
    // walls. Seen from inside a house, a lamp on another storey of it lights
    // the walls of the room you stand in from above; it is left off, but for
    // the stair's, which you look up and down the well at.
    let hidden = |index: usize| {
        within.is_some_and(|room| {
            let (.., root, floor, _) = ranked[room];
            let (.., other, height, stair) = ranked[index];
            other == root && (height - floor).abs() > 1.0 && !stair
        })
    };
    let mut on = vec![false; ranked.len()];
    let mut drawn = 0;
    for &index in &order {
        if drawn == budget.max || ranked[index].0 > budget.reach {
            break;
        }
        if !hidden(index) {
            on[index] = true;
            drawn += 1;
        }
    }
    // The one shadowed light: the camera's room's.
    let shadowed = within;

    for (index, (_, mut point, mut visibility)) in lights.iter_mut().enumerate() {
        let wanted = if on[index] {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        visibility.set_if_neq(wanted);
        let shadows = budget.shadows && on[index] && shadowed == Some(index);
        if point.shadow_maps_enabled != shadows
            || (point.intensity - lumens).abs() > 1.0
            || point.color != colour
        {
            point.shadow_maps_enabled = shadows;
            point.intensity = lumens;
            point.color = colour;
        }
    }
}

/// Ease the camera's exposure toward the indoor or the outdoor value; set it
/// at once while no player is controlled, as in a still, which is taken a
/// fixed number of frames after it is placed.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn adapt_exposure(
    mut commands: Commands,
    time: Res<Time>,
    day: Option<Res<DayCycle>>,
    mut indoors: ResMut<Indoors>,
    mut cameras: Query<(Entity, &GlobalTransform, Option<&mut Exposure>), With<SliceCamera>>,
    players: Query<&Player>,
    roots: Query<&GlobalTransform>,
    lights: Query<&RoomLight>,
) {
    let Some((camera, at, exposure)) = cameras.iter_mut().next() else {
        return;
    };
    let eye = at.translation();
    // In by the margin to come in, out by it to go out.
    let margin = if indoors.0 { -HYSTERESIS } else { HYSTERESIS };
    let now = lights.iter().any(|light| {
        roots
            .get(light.root)
            .is_ok_and(|root| inside(&light.room, local(root, &light.room, eye), margin))
    });
    indoors.set_if_neq(Indoors(now));

    let n = night(day.map_or(12.0, |day| day.hour));
    let open = INDOOR_DAY_EV + (INDOOR_NIGHT_EV - INDOOR_DAY_EV) * n;
    let target = if now { OUTDOOR_EV - open } else { OUTDOOR_EV };
    let Some(mut exposure) = exposure else {
        commands
            .entity(camera)
            .insert(Exposure { ev100: OUTDOOR_EV });
        return;
    };
    let placed = players.iter().any(|player| !player.controlled);
    let follow = if placed {
        1.0
    } else {
        1.0 - (-time.delta_secs() / ADAPT_SECONDS).exp()
    };
    let ev = exposure.ev100 + (target - exposure.ev100) * follow;
    if (ev - exposure.ev100).abs() > 1e-5 {
        exposure.ev100 = ev;
    }
}
