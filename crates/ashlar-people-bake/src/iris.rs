//! A character owns the pigment. Fine radial fibres, a broken collarette
//! and the dark limbal ring end at the source's sclera. Catch lights come
//! from the cornea in the game so they move when the head turns.
use crate::maps::{linear_to_srgb, srgb_to_linear};
use ashlar_people::{CharacterSpec, PackImage, pack::Iris};
use ashlar_people_skin::RgbaImage;
use glam::{Vec3, vec2, vec3};

fn fade(a: f32, b: f32, t: f32) -> f32 {
    let u = ((t - a) / (b - a)).clamp(0., 1.);
    u * u * (3. - 2. * u)
}

fn pigment(colour: Vec3, phase: f32, radius: f32, angle: f32) -> Vec3 {
    let radius = radius.max(0.);
    let pupil = 0.395 + phase.cos() * 0.025;
    let ink = vec3(0.002, 0.0016, 0.0026);
    if radius < pupil - 0.024 {
        return ink;
    }
    let drift = (angle * 9. + phase).sin() * 0.025 + (angle * 24. - phase).sin() * 0.011;
    let theta = angle + drift * (radius - 0.7);
    let strand = |count: f32, offset: f32| (theta * count + offset + phase).sin();
    let long = strand(83., radius * 1.1) * strand(38., -radius * 4.);
    let short = strand(179., radius * 1.6) * strand(113., -radius * 2.6);
    let spokes =
        (0.18 * strand(26., radius) + 0.15 * strand(55., radius * 2.) + 0.42 * long + 0.29 * short)
            .clamp(-0.75, 0.85);
    let boundary = 0.58 + drift + 0.045 * long + 0.015 * short;
    let warm = 1. - fade(boundary - 0.04, boundary + 0.03, radius);
    let ring = 1. - fade(0.015, 0.07, (radius - boundary).abs());
    let rim = fade(0.79 + 0.025 * long, 0.98, radius);
    let fibre = colour * (0.76 + 0.66 * spokes + ring * 0.24);
    let amber = vec3(1.28, 0.84, 0.44) * fibre + vec3(0.026, 0.009, 0.001);
    let outer = fibre
        .lerp(amber, warm * 0.62)
        .lerp(colour * 0.16 + ink, rim);
    ink.lerp(outer, fade(pupil - 0.02, pupil + 0.027, radius))
}

pub(super) fn paint(image: &PackImage, layout: Iris, spec: &CharacterSpec) -> RgbaImage {
    let mut data = image.rgba.clone();
    let width = image.width as usize;
    let origin = glam::Vec2::from(layout.centre) * vec2(image.width as f32, image.height as f32);
    let scale = image.width as f32 * layout.radius;
    let tone = Vec3::from(spec.appearance.eye_color).clamp(Vec3::splat(0.008), Vec3::splat(0.75));
    let phase = (spec.seed as u32 ^ (spec.seed >> 32) as u32).wrapping_mul(0x9e37_79b9) as f32
        * (std::f32::consts::TAU / u32::MAX as f32)
        + origin.x * 0.23;
    for (i, texel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let offset = (vec2((i % width) as f32 + 0.5, (i / width) as f32 + 0.5) - origin) / scale;
        let radius = offset.length();
        if radius >= 1.04 {
            continue;
        }
        let iris = pigment(tone, phase, radius, offset.y.atan2(offset.x));
        for (pixel, value) in texel[..3].iter_mut().zip(iris.to_array()) {
            let t = fade(0.96, 1.04, radius);
            *pixel = linear_to_srgb(value * (1. - t) + srgb_to_linear(*pixel) * t);
        }
    }
    RgbaImage {
        width: image.width,
        height: image.height,
        is_srgb: true,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_eye_colour_leaves_the_white_and_the_pupil_alone() {
        let source = PackImage {
            name: "eye".into(),
            width: 128,
            height: 128,
            srgb: true,
            repeat_u: false,
            repeat_v: false,
            rgba: [210, 205, 203, 87].repeat(128 * 128),
        };
        let layout = Iris {
            centre: [0.5, 0.5],
            radius: 0.25,
        };
        let mut actor = CharacterSpec::default();
        actor.appearance.eye_color = [0.15, 0.23, 0.38];
        let grey = paint(&source, layout, &actor);
        actor.appearance.eye_color = [0.18, 0.07, 0.02];
        let brown = paint(&source, layout, &actor);
        assert_eq!(brown.data, paint(&source, layout, &actor).data);
        let centre = 4 * (64 * 128 + 64);
        assert_eq!(grey.data[..512], source.rgba[..512]);
        assert_eq!(
            grey.data[centre..centre + 4],
            brown.data[centre..centre + 4]
        );
        let iris = centre + 4 * 22;
        assert!(grey.data[iris + 2] > brown.data[iris + 2]);
        assert!(brown.data.as_chunks::<4>().0.iter().all(|v| v[3] == 87));
    }
}
