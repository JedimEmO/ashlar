//! The collider a terrain chunk hands a game is the ground it draws.
//!
//! A game that walks on a chunk without a physics engine asks the chunk's
//! [`PropCollider::HeightField`] for the height under a point. That answer is
//! only worth having if it is the surface level zero draws, triangle for
//! triangle, so a walker's feet meet the ground a player sees.

use ashlar::prop::{Prop, PropCollider};
use ashlar_terrain::{PathSpline, TerrainSpec, generate_terrain};

/// A 32 m river-valley chunk at 33 × 33 samples with a road across it and no
/// river, so the grid has both the valley's relief and the road's grading.
fn chunk() -> Prop {
    let mut spec = TerrainSpec::river_valley("terrain:height-at", 5005).with_path(PathSpline::new(
        vec![[-20.0, -6.0], [0.0, 3.0], [20.0, 9.0]],
        3.75,
        2.4,
        "library:soi-cobblestone",
    ));
    spec.size_xz = [32.0, 32.0];
    spec.grid_resolution = [33, 33];
    generate_terrain(&spec).expect("the chunk generates")
}

/// Where a vertical line through `point` (`[x, z]`) meets the triangles of `positions`
/// and `indices`, or `None` when it misses them all.
fn vertical_hit(
    positions: &[ashlar::glam::DVec3],
    indices: &[u32],
    point: [f64; 2],
) -> Option<f64> {
    for triangle in indices.as_chunks::<3>().0 {
        let [first, second, third] = triangle.map(|corner| positions[corner as usize]);
        let along_second = [second.x - first.x, second.z - first.z];
        let along_third = [third.x - first.x, third.z - first.z];
        let area = along_second[0] * along_third[1] - along_second[1] * along_third[0];
        if area.abs() < 1e-12 {
            continue;
        }
        let offset = [point[0] - first.x, point[1] - first.z];
        let to_second = (offset[0] * along_third[1] - offset[1] * along_third[0]) / area;
        let to_third = (along_second[0] * offset[1] - along_second[1] * offset[0]) / area;
        if to_second >= -1e-9 && to_third >= -1e-9 && to_second + to_third <= 1.0 + 1e-9 {
            return Some(
                first.y + to_second * (second.y - first.y) + to_third * (third.y - first.y),
            );
        }
    }
    None
}

#[test]
fn the_height_field_is_the_surface_level_zero_draws() {
    let prop = chunk();
    let collider = prop
        .colliders
        .iter()
        .find(|collider| matches!(collider, PropCollider::HeightField { .. }))
        .expect("a terrain chunk carries a height field");
    let top = prop.levels[0]
        .pieces
        .iter()
        .find(|piece| piece.material == "showcase:valley-terrain")
        .expect("level zero has a top piece wearing the splat material");

    // A 20 × 20 grid of points over the chunk, each nudged by a seeded hash so
    // they land all over their cells rather than on one spot of each.
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        #[expect(
            clippy::cast_precision_loss,
            reason = "a fraction from the top 53 bits"
        )]
        let fraction = (state >> 11) as f64 / (1u64 << 53) as f64;
        fraction
    };
    let mut worst = 0.0_f64;
    for row in 0..20u8 {
        for column in 0..20u8 {
            let x = -16.0 + (f64::from(column) + next()) * 1.6;
            let z = -16.0 + (f64::from(row) + next()) * 1.6;
            let drawn = vertical_hit(&top.mesh.positions, &top.mesh.indices, [x, z])
                .unwrap_or_else(|| panic!("the top piece covers ({x}, {z})"));
            let field = collider
                .height_at(x, z)
                .unwrap_or_else(|| panic!("the height field covers ({x}, {z})"));
            let off = (drawn - field).abs();
            worst = worst.max(off);
            assert!(
                off < 1e-3,
                "at ({x:.3}, {z:.3}) the drawn ground is {drawn:.5} m and the field says {field:.5} m"
            );
        }
    }
    println!("worst difference over 400 points: {worst:.2e} m");
}
