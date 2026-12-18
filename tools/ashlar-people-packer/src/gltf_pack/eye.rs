//! Measure a single, dark pupil in a square eye map. Artists can specify
//! coordinates for any map where that assumption does not hold.
use anyhow::{Result, ensure};
use ashlar_people::{PackImage, pack::Iris};
use glam::vec2;
use serde::{Deserialize, Serialize};

/// How an eye map places the iris.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum IrisSource {
    /// Find a dark circular pupil near the centre and the pale sclera around it.
    Measure,
    /// Use a known centre and radius.
    At(Iris),
}

impl IrisSource {
    pub(super) fn layout(&self, image: &PackImage) -> Result<Iris> {
        if let Self::At(place) = self {
            return Ok(*place);
        }
        let (width, height) = (image.width as usize, image.height as usize);
        ensure!(
            width == height && width >= 64 && image.rgba.len() == width * height * 4,
            "measuring an iris needs a square eye map at least 64 pixels across"
        );
        let pixels = image.rgba.as_chunks::<4>().0;
        let colour = |x: usize, y: usize| {
            let [r, g, b, _] = pixels[y * width + x];
            (u16::from(r) + u16::from(g) + u16::from(b)) / 3
        };
        let middle = width as f32 * 0.5;
        let mut count = 0.;
        let mut sum = glam::Vec2::ZERO;
        for y in width / 4..width * 3 / 4 {
            for x in width / 4..width * 3 / 4 {
                if colour(x, y) < 25 {
                    count += 1.;
                    sum += vec2(x as f32 + 0.5, y as f32 + 0.5);
                }
            }
        }
        ensure!(count > 0., "no dark pupil, specify the iris with At");
        let centre = sum / count;
        let pupil = (count / std::f32::consts::PI).sqrt();
        let extent = width as f32;
        ensure!(
            (centre - glam::Vec2::splat(middle)).length() < extent * 0.16
                && (0.025..0.195).contains(&(pupil / extent))
                && colour(centre.x as usize, centre.y as usize) < 25,
            "could not isolate a dark pupil, specify the iris with At"
        );
        // Take the median, so a catch light or a blood vessel cannot set the radius.
        let mut distances = Vec::new();
        for ray in 0..64 {
            let angle = std::f32::consts::TAU * ray as f32 / 64.;
            let direction = vec2(angle.cos(), angle.sin());
            for distance in pupil as usize..width / 2 {
                let at = centre + direction * distance as f32;
                if at.min_element() < 0. || at.max_element() >= extent {
                    break;
                }
                if colour(at.x as usize, at.y as usize) > 153 {
                    distances.push(distance);
                    break;
                }
            }
        }
        ensure!(
            distances.len() >= 48,
            "cannot distinguish the iris from the sclera, specify it with At"
        );
        distances.sort_unstable();
        let radius = distances[distances.len() / 2] as f32;
        ensure!(
            radius > 1.25 * pupil
                && radius < 0.45 * extent
                && distances[distances.len() * 3 / 4] - distances[distances.len() / 4] < width / 15,
            "could not measure a round iris, specify it with At"
        );
        Ok(Iris {
            centre: (centre / extent).to_array(),
            radius: radius / extent,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_an_off_centre_pupil_and_rejects_a_blank_map() {
        let mut image = PackImage {
            name: "eye".into(),
            width: 100,
            height: 100,
            srgb: true,
            repeat_u: false,
            repeat_v: false,
            rgba: vec![200; 40000],
        };
        assert!(IrisSource::Measure.layout(&image).is_err());
        for (i, texel) in image.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (i % 100) as f32 + 0.5 - 47.;
            let y = (i / 100) as f32 + 0.5 - 54.;
            let d = x.hypot(y);
            texel.fill(if d < 10. {
                8
            } else if d < 24. {
                90
            } else {
                210
            });
        }
        let place = IrisSource::Measure.layout(&image).expect("a circular iris");
        assert_eq!(place.centre, [0.47, 0.54]);
        assert!((place.radius - 0.24).abs() < 0.015);
    }
}
