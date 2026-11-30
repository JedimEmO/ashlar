//! Enamel signs with lettering built in rows like the shelter's printed type.
use super::{Geometry, block};

pub(in crate::city) fn word(text: &str, size: f64) -> Geometry {
    let mut shapes = Vec::new();
    for (column, ch) in (0_u32..).zip(text.chars().rev()) {
        let mut rows = match ch {
            '2' => [7, 1, 7, 4, 7],
            '3' => [7, 1, 3, 1, 7],
            'A' => [2, 5, 7, 5, 5],
            'B' => [6, 5, 6, 5, 6],
            'C' => [7, 4, 4, 4, 7],
            'D' => [6, 5, 5, 5, 6],
            'E' => [7, 4, 6, 4, 7],
            'F' => [7, 4, 6, 4, 4],
            'G' => [7, 4, 5, 5, 7],
            'H' => [5, 5, 7, 5, 5],
            'I' => [7, 2, 2, 2, 7],
            'K' => [5, 5, 6, 5, 5],
            'L' => [4, 4, 4, 4, 7],
            'N' => [5, 7, 7, 5, 5],
            'O' => [7, 5, 5, 5, 7],
            'P' => [7, 5, 7, 4, 4],
            'R' => [6, 5, 6, 5, 5],
            'S' => [7, 4, 7, 1, 7],
            'T' => [7, 2, 2, 2, 2],
            'U' => [5, 5, 5, 5, 7],
            'W' => [5, 5, 7, 7, 5],
            'Y' => [5, 5, 2, 2, 2],
            _ => [0; 5],
        };
        // Each unbroken vertical stroke is one ink strip. The small gap
        // between strokes keeps diagonal joins from meeting at only an edge.
        for bit in 0..3 {
            let mask = 4 >> bit;
            for top in 0..5_usize {
                if rows[top] & mask == 0 {
                    continue;
                }
                let mut end = top;
                while end < 5 && rows[end] & mask != 0 {
                    rows[end] &= !mask;
                    end += 1;
                }
                let y = f64::from(u32::try_from(5 - end).unwrap_or(0));
                let height = f64::from(u32::try_from(end - top).unwrap_or(0));
                shapes.push(block(
                    [size * 0.97, size * (height - 0.03), 0.006],
                    [
                        (f64::from(column) * 4.0 + f64::from(2 - bit)) * size,
                        y * size,
                        0.0,
                    ],
                ));
            }
        }
    }
    Geometry::union_all(shapes)
}

/// A two-ink night service poster. The sun sinks behind three bridge arches.
fn poster() -> Vec<(&'static str, Geometry, &'static str)> {
    use super::{FRAC_PI_2, Pose, at, plate};
    let sun = Geometry::cylinder(0.205, 0.009, 32)
        .placed(Pose::at([0.12, 1.07, -0.026]).rotated(glam::DQuat::from_rotation_x(FRAC_PI_2)));
    let mut span = block([0.84, 0.36, 0.012], [-0.42, 0.65, -0.041]);
    for x in [-0.28, 0.0, 0.28] {
        let arch = Geometry::cylinder(0.104, 0.05, 24)
            .placed(Pose::at([x, 0.72, -0.06]).rotated(glam::DQuat::from_rotation_x(FRAC_PI_2)));
        span = span.subtract(arch.union(block([0.208, 0.13, 0.05], [x - 0.104, 0.59, -0.06])));
    }
    vec![
        (
            "sheet",
            plate([0.98, 1.60, 0.012], [-0.49, 0.0, -0.012]),
            "paper",
        ),
        ("sun", sun, "amber"),
        ("viaduct", span, "ink"),
        (
            "heading",
            at(word("NIGHT", 0.038), Pose::at([-0.38, 1.33, -0.023])),
            "ink",
        ),
        (
            "service",
            at(word("LINE", 0.046), Pose::at([-0.38, 0.29, -0.023])),
            "ink",
        ),
        (
            "rule",
            block([0.80, 0.03, 0.006], [-0.40, 0.21, -0.019]),
            "amber",
        ),
        (
            "stops",
            block([0.16, 0.026, 0.007], [-0.40, 0.12, -0.021])
                .arrayed(4, Pose::at([0.20, 0.0, 0.0])),
            "ink",
        ),
    ]
}

pub(in crate::city) fn lightbox(part: super::PartBuilder) -> super::PartBuilder {
    use super::{Collision, Element, FRAC_PI_2, at, plate, spot};
    let mut part = part.element(
        Element::new(
            "lightbox-case",
            plate([0.15, 1.72, 1.10], [2.66, 0.63, -0.55]),
            "metal",
        )
        .collision(Collision::Bounds),
    );
    for (side, x, turn) in [("kerb", 2.813, -FRAC_PI_2), ("bench", 2.657, FRAC_PI_2)] {
        let face = spot(x, 0.69, 0.0, turn);
        for (id, shape, slot) in poster() {
            part = part.element(Element::new(
                format!("poster-{side}-{id}"),
                at(shape, face),
                slot,
            ));
        }
    }
    part
}
