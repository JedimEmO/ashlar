//! A pruned broadleaf grown into the envelope between a shop and its street lamp.
use super::{Collision, Element, Geometry, Part, Pose, UvMode, ValidationError};
use ashlar::{StandIn, glam::DVec3};
use ashlar_organic::{TreeSpec, generate_tree};

pub(in crate::city) const TREES: [&str; 2] = ["city:street-tree", "city:street-tree-upright"];

pub(super) fn tree(variant: usize) -> Result<Part, ValidationError> {
    let id = TREES[variant];
    let mut spec = TreeSpec::broadleaf(id, [19, 83][variant]);
    spec.height = [7.2, 7.6][variant];
    spec.crown_radius = 1.65;
    spec.trunk_radius = 0.14;
    spec.foliage_clusters = 490;
    let mut tree = generate_tree(&spec)?;
    let horizontal = shape_crown(&mut tree, spec.height);
    thin_cards(&mut tree.levels[0].pieces[1].mesh);
    let pit = Geometry::cuboid([1.32, 0.012, 0.82]).placed(Pose::at([-0.66, 0.0, -0.41]));
    let opening = Geometry::cylinder(0.19, 0.10, 12).placed(Pose::at([0.0, -0.02, 0.0]));
    let bars = Geometry::cuboid([0.042, 0.022, 0.74])
        .placed(Pose::at([-0.60, 0.013, -0.37]))
        .arrayed(15, Pose::at([0.082, 0.0, 0.0]))
        .subtract(opening);
    let mut part = Part::builder(id)
        .element(Element::new("earth", pit, "dark"))
        .element(Element::new("grille", bars, "metal").lod_size(0.0));
    let mut silhouette = super::impostor::crown(&tree.levels[0].pieces[1].mesh);
    silhouette.colors = Some(vec![[0.27, 0.62, 0.16, 1.0]; silhouette.positions.len()]);
    // At street-block distances the texture on an individual branch is
    // subpixel. Tint the coarse limbs and the crossed profile on the same
    // neutral pavement material already drawn by every block.
    let mut limbs = tree.levels[2].pieces[0].mesh.clone();
    limbs.colors = Some(vec![[0.40, 0.26, 0.15, 1.0]; limbs.positions.len()]);
    let mut distant_limbs = limbs.clone();
    distant_limbs.attributes.clear();
    silhouette.append(&distant_limbs)?;
    part = part
        .element(
            Element::new("crown-impostor", Geometry::surface_mesh(silhouette), "walk")
                .uv(UvMode::Intrinsic)
                .standalone()
                .stand_in(StandIn::from_size(1.0))
                .far(),
        )
        .element(
            Element::new("wood-2", Geometry::surface_mesh(limbs), "walk")
                .uv(UvMode::Intrinsic)
                .standalone()
                .stand_in(StandIn::from_size(0.0))
                .lod_size(1.0),
        );
    for (lod, level) in tree.levels.into_iter().take(2).enumerate() {
        for (index, piece) in level.pieces.into_iter().enumerate() {
            if lod == 0 && index == 0 {
                continue;
            }
            let name = ["wood", "leaves"][index];
            let mut element = Element::new(
                format!("{name}-{lod}"),
                Geometry::surface_mesh(piece.mesh),
                ["bark", "sprig"][index],
            )
            .uv(UvMode::Intrinsic)
            .standalone();
            // The near tree uses main branches without their fine twig tubes.
            element = if lod == 1 && index == 1 {
                element.stand_in(StandIn::from_size(0.0)).lod_size(1.0)
            } else {
                element.lod_size(0.0)
            };
            part = part.element(element);
        }
    }
    // A narrow heart inside the grown stem is the only walk collision.
    part.element(
        Element::new(
            "trunk",
            Geometry::cylinder(spec.trunk_radius * horizontal * 0.86, 2.58, 10)
                .placed(Pose::at([0.0, 0.004, 0.0])),
            "bark",
        )
        .collision(Collision::Hull)
        .lod_size(0.0),
    )
    .build()
}

/// Fit all generated levels to the same clear stem and crown radius.
fn shape_crown(tree: &mut ashlar::prop::Prop, height: f64) -> f64 {
    let leaf_base = tree
        .levels
        .iter()
        .flat_map(|l| &l.pieces[1].mesh.positions)
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    let top = tree.bounds[1].y;
    let radius = tree
        .levels
        .iter()
        .flat_map(|level| &level.pieces)
        .flat_map(|p| &p.mesh.positions)
        .map(|p| p.x.hypot(p.z))
        .fold(0.0, f64::max);
    let horizontal = 1.62 / radius;
    // Raise the skirt while keeping the roots in their pit. Transform the
    // normals by the inverse scale so the upper and lower crown still shade round.
    for level in &mut tree.levels {
        for piece in &mut level.pieces {
            for (p, n) in piece.mesh.positions.iter_mut().zip(&mut piece.mesh.normals) {
                let vertical = if p.y <= leaf_base {
                    2.62 / leaf_base
                } else {
                    (height - 2.62) / (top - leaf_base)
                };
                let y = if p.y <= leaf_base {
                    p.y * vertical
                } else {
                    2.62 + (p.y - leaf_base) * vertical
                };
                *p = DVec3::new(horizontal * p.x, y, horizontal * p.z);
                *n = (*n / DVec3::new(horizontal, vertical, horizontal)).normalize_or_zero();
            }
        }
    }
    horizontal
}

/// A broadleaf sprig is a flat quad of two consecutive triangles. Thin whole
/// sprigs so each remaining atlas cell still has both halves and all its wind
/// samples. Welding compacts the unused vertices and their named streams.
fn thin_cards(mesh: &mut ashlar::TriangleMesh) {
    mesh.indices = mesh
        .indices
        .as_chunks::<6>()
        .0
        .iter()
        .enumerate()
        .filter(|(i, _)| matches!(i % 5, 0 | 2))
        .flat_map(|(_, card)| card.iter().copied())
        .collect();
    mesh.sources = mesh
        .sources
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .filter(|(i, _)| matches!(i % 5, 0 | 2))
        .flat_map(|(_, card)| card.iter().copied())
        .collect();
    mesh.weld(1e-8);
}
