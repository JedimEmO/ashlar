//! The space sky's numbers, with no device: its uniform, its checks, its
//! environment cubemap and the dome stages it shares with the atmosphere's
//! sky.
//!
//! What it draws is `tests/draw.rs`'s `the_space_dome_draws_stars_and_a_lit_planet`,
//! on a GPU.

use ashlar_bevy::space::{
    AshlarPlanet, AshlarSpace, AshlarSpaceUniform, SPACE_CUBEMAP_SIDE, SPACE_WESL,
    space_environment_cubemap,
};
use bevy::prelude::*;

/// The station's sky: the default sun, stars and band, and the default planet
/// below the horizon to the north.
fn station() -> AshlarSpace {
    AshlarSpace {
        planet: Some(AshlarPlanet::default()),
        ..AshlarSpace::default()
    }
}

#[test]
fn the_uniform_round_trips_the_space() {
    let mut space = station();
    space.seed = 0xdead_beef;
    if let Some(planet) = space.planet.as_mut() {
        planet.turn = 1.25;
        planet.pole = Vec3::new(0.1, 0.99, 0.0).normalize();
    }
    let uniform = AshlarSpaceUniform::from_space(&space);
    assert_eq!(uniform.to_space(), space);
    let empty = AshlarSpace::default();
    assert_eq!(AshlarSpaceUniform::from_space(&empty).to_space(), empty);
    assert!(
        AshlarSpaceUniform::from_space(&empty).galaxy.w < 0.5,
        "a sky with no planet must say so to the shader"
    );
}

#[test]
fn check_refuses_a_bent_direction_and_a_planet_past_the_horizon() {
    assert_eq!(station().check(), Ok(()));
    let bent = AshlarSpace {
        sun: Vec3::new(0.0, 2.0, 0.0),
        ..station()
    };
    let refused = bent.check().expect_err("a sun direction of length 2");
    assert!(refused.starts_with("sun "), "{refused}");
    let mut wide = station();
    if let Some(planet) = wide.planet.as_mut() {
        planet.radius = 1.5;
    }
    let refused = wide.check().expect_err("a planet radius of 1.5 rad");
    assert!(refused.starts_with("planet.radius"), "{refused}");
    let mut pole = station();
    pole.galaxy_pole = Vec3::ZERO;
    assert!(pole.check().is_err());
}

#[test]
fn the_station_sky_lights_a_room_by_tens_of_lux() {
    let lux = station().environment_illuminance();
    assert!((20.0..=200.0).contains(&lux), "{lux} lux");
    // With no planet only starlight is left.
    let dark = AshlarSpace::default().environment_illuminance();
    assert!(dark > 0.0 && dark < 0.1, "{dark} lux");
}

/// The texel `dir` falls in, as linear RGB, read from `image` in Bevy's
/// cubemap layout (`+X, -X, +Y, -Y, +Z, -Z`, each face's rows down `-Y` or
/// along `+Z`), written here again so the test does not read the cubemap
/// through the function that wrote it.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "texel indices on a 64-texel face"
)]
fn texel(image: &Image, dir: Vec3) -> [f32; 3] {
    let a = dir.abs();
    let (face, u, v) = if a.x >= a.y && a.x >= a.z {
        if dir.x > 0.0 {
            (0, -dir.z / a.x, -dir.y / a.x)
        } else {
            (1, dir.z / a.x, -dir.y / a.x)
        }
    } else if a.y >= a.z {
        if dir.y > 0.0 {
            (2, dir.x / a.y, dir.z / a.y)
        } else {
            (3, dir.x / a.y, -dir.z / a.y)
        }
    } else if dir.z > 0.0 {
        (4, dir.x / a.z, -dir.y / a.z)
    } else {
        (5, -dir.x / a.z, -dir.y / a.z)
    };
    let side = SPACE_CUBEMAP_SIDE as usize;
    let at = |x: f32| ((f32::midpoint(x, 1.0) * side as f32) as usize).min(side - 1);
    let index = face * side * side + at(v) * side + at(u);
    let channels = channels(image);
    [
        channels[index * 4],
        channels[index * 4 + 1],
        channels[index * 4 + 2],
    ]
}

/// Every channel of every texel of `image`, as `f32`.
fn channels(image: &Image) -> Vec<f32> {
    let data = image.data.as_ref().expect("the cubemap carries its bytes");
    data.as_chunks::<2>()
        .0
        .iter()
        .map(|pair| half::f16::from_bits(u16::from_le_bytes(*pair)).to_f32())
        .collect()
}

#[test]
fn the_cubemap_holds_the_sun_and_the_planet_and_is_the_same_every_time() {
    let space = station();
    let first = space_environment_cubemap(&space);
    let second = space_environment_cubemap(&space);
    assert_eq!(first.data, second.data, "two calls wrote different bytes");
    let side = SPACE_CUBEMAP_SIDE;
    assert_eq!(
        (first.width(), first.height()),
        (side, side),
        "the face size"
    );
    assert_eq!(first.texture_descriptor.size.depth_or_array_layers, 6);

    let all = channels(&first);
    let mut lumas: Vec<f32> = all
        .as_chunks::<4>()
        .0
        .iter()
        .map(|t| 0.2126 * t[0] + 0.7152 * t[1] + 0.0722 * t[2])
        .collect();
    lumas.sort_by(f32::total_cmp);
    let median = lumas[lumas.len() / 2];
    assert!(
        median > 0.0,
        "no starlight floor: the median texel is black"
    );
    let luma = |rgb: [f32; 3]| 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    let sun = luma(texel(&first, space.sun));
    assert!(
        sun >= 10.0 * median,
        "the sun's texel {sun} is not ten times the median {median}"
    );
    let planet = space.planet.as_ref().expect("the station has a planet");
    let disc = luma(texel(&first, planet.centre));
    assert!(
        disc >= 10.0 * median,
        "the planet's centre {disc} is not lit over the median {median}"
    );
    // Half lit, with the sun square to the planet: the limb towards the sun
    // outshines the one away from it, rim and all.
    let quarter = AshlarSpace {
        sun: Vec3::X,
        ..station()
    };
    let halved = space_environment_cubemap(&quarter);
    let limb = |sign: f32| {
        let dir = (planet.centre + Vec3::X * sign * planet.radius.tan() * 0.8).normalize();
        luma(texel(&halved, dir))
    };
    assert!(
        limb(1.0) > 3.0 * limb(-1.0),
        "lit limb {} against dark limb {}",
        limb(1.0),
        limb(-1.0)
    );
}

/// The text of `source` from the first `start` to the first `end` after it,
/// both excluded.
fn between<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let from = source.find(start).unwrap_or_else(|| panic!("no {start:?}")) + start.len();
    let to = source[from..]
        .find(end)
        .unwrap_or_else(|| panic!("no {end:?} after {start:?}"));
    &source[from..from + to]
}

#[test]
fn the_space_dome_shares_the_sky_domes_vertex_and_prepass() {
    let sky = ashlar_bevy::environment::SKY_WESL;
    // In `sky.wesl` the shared stages run from the vertex input to the end
    // of the prepass fragment, the line before the first function the main
    // pass alone has.
    let shared = format!(
        "struct Vertex {{{}",
        between(
            sky,
            "struct Vertex {",
            "\n@if(!PREPASS_PIPELINE) fn sky_grad2"
        )
    );
    let copied = between(SPACE_WESL, "// dome: begin\n", "// dome: end\n");
    assert!(
        copied.contains("fn vertex(") && copied.contains("MOTION_VECTOR_PREPASS"),
        "the dome block of space.wesl lost its stages"
    );
    assert_eq!(
        copied, shared,
        "space.wesl's dome block has drifted from sky.wesl's vertex and prepass"
    );
}
