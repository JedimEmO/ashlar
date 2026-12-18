//! A character owns the pigment. Fine radial fibres, a broken collarette
//! and the dark limbal ring end at the source's sclera. Catch lights come
//! from the cornea in the game so they move when the head turns.
use crate::maps::{linear_to_srgb, srgb_to_linear};
use ashlar_people::{CharacterSpec, PackImage, pack::Iris};
use ashlar_people_skin::RgbaImage;
use glam::{Vec3, vec2, vec3};

/// The eye shader measures the iris in a centred, square UV frame. Map
/// vertices there, then apply the inverse transform for texture sampling.
/// The source can be a rectangle and the pupil can be off centre. Keep
/// rotated and mirrored atlases on their original tangent basis.
pub(super) fn cornea(
    uvs: &mut [[f32; 2]],
    image: &PackImage,
    layout: Iris,
    transform: [f32; 6],
) -> Option<[f32; 6]> {
    use ashlar_people_skin::IRIS_RADIUS_UV;
    let [sx, skew_y, skew_x, sy, x, y] = transform;
    if uvs.is_empty() || skew_x != 0. || skew_y != 0. || sx <= 0. || sy <= 0. {
        return None;
    }
    let centre = glam::Vec2::from(layout.centre);
    let size =
        vec2(1., image.width as f32 / image.height as f32) * (layout.radius / IRIS_RADIUS_UV);
    if !size.is_finite() || size.min_element() < 1e-5 {
        return None;
    }
    for uv in uvs {
        let at = glam::Vec2::from(*uv) * vec2(sx, sy) + vec2(x, y);
        *uv = ((at - centre) / size + glam::Vec2::splat(0.5)).to_array();
    }
    let offset = centre - size * 0.5;
    Some([size.x, 0., 0., size.y, offset.x, offset.y])
}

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
    fn a_displaced_iris_on_a_rectangular_atlas_is_centred_then_reads_its_own_pixels() {
        let source = PackImage {
            name: "cornea".into(),
            width: 128,
            height: 64,
            srgb: true,
            repeat_u: false,
            repeat_v: false,
            rgba: vec![255; 128 * 64 * 4],
        };
        let layout = Iris {
            centre: [0.43, 0.54],
            radius: 0.11,
        };
        let initial = [[0.66, 0.54], [0.88, 0.54], [0.66, 0.76], [0.11, 0.09]];
        let mut projected = initial;
        let transform = [0.5, 0., 0., 1., 0.1, 0.];
        let [width, _, _, height, left, top] =
            cornea(&mut projected, &source, layout, transform).expect("iris transform");
        let radius = ashlar_people_skin::IRIS_RADIUS_UV;
        let centre = glam::Vec2::splat(0.5);
        for (i, [u, v]) in projected.into_iter().enumerate() {
            let [x, y] = initial[i];
            let sampled = vec2(left + width * u, top + height * v);
            assert!(sampled.distance(vec2(0.5 * x + 0.1, y)) < 1e-6);
            if i < 3 {
                let r = if i == 0 { 0. } else { radius };
                assert!((vec2(u, v).distance(centre) - r).abs() < 1e-6);
            }
        }
        let before = projected;
        assert!(cornea(&mut projected, &source, layout, [0., 1., -1., 0., 0., 0.]).is_none());
        assert_eq!(before, projected);
    }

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
