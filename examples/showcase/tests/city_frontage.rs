//! Street furniture must clear the pedestrian route and the whole motion of a door.
use ashlar::{Collision, LodPolicy, Pose};
use ashlar_showcase::{Scene, building, city};
use glam::DVec3;

fn footprint(bounds: [DVec3; 2], pose: Pose) -> [DVec3; 2] {
    let [min, max] = bounds;
    let mut low = DVec3::splat(f64::INFINITY);
    let mut high = -low;
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                let corner = pose.transform_point(DVec3::new(x, y, z));
                low = low.min(corner);
                high = high.max(corner);
            }
        }
    }
    [low, high]
}

// A single organic mesh contains roots and high scaffold limbs. Clip it at
// head height before measuring the pavement used by a standing person.
fn walking_bounds(geometry: &ashlar::Geometry, pose: Pose, bounds: [DVec3; 2]) -> [DVec3; 2] {
    let ashlar::Shape::SurfaceMesh { mesh } = &geometry.shape else {
        return bounds;
    };
    let pose = pose.compose(geometry.pose);
    let ceiling = city::KERB + 1.8;
    let mut low = DVec3::splat(f64::INFINITY);
    let mut high = -low;
    for tri in mesh.triangles() {
        let points = tri.map(|p| pose.transform_point(p));
        for i in 0..3 {
            let a = points[i];
            let b = points[(i + 1) % 3];
            if a.y <= ceiling {
                low = low.min(a);
                high = high.max(a);
                if b.y > ceiling {
                    let edge = a.lerp(b, (ceiling - a.y) / (b.y - a.y));
                    low = low.min(edge);
                    high = high.max(edge);
                }
            }
        }
    }
    [low, high]
}

fn is_frontage_fitting(part: &str) -> bool {
    matches!(
        part,
        "city:cycle-rack"
            | "city:lamp"
            | "city:tram-stop"
            | "city:street-tree-upright"
            | "city:street-tree"
            | "city:bench"
            | "city:billboard"
            | "city:newsstand"
            | "city:vending"
            | "city:bollard"
            | "city:stall"
            | "city:noodle-bar"
            | "city:display-rack"
            | "city:aisle-shelf"
            | "city:barrier-post"
            | "city:shipping-case"
            | "city:counter-stool"
            | "city:fluted-counter"
            | "city:chiller-front"
    )
}

#[test]
fn furniture_clears_the_walk_and_the_swept_door_leaves() {
    let scene = building(Scene::Metropolis).expect("the default metropolis builds");
    let near = scene
        .simplified(&LodPolicy::default())
        .expect("the near recipe validates")
        .expect("the near level contains buildings");
    let mut fittings = Vec::new();
    let mut sweeps = Vec::new();
    for instance in &near.recipe().instances {
        let part = near
            .part(&instance.part)
            .expect("a placed part is registered");
        if is_frontage_fitting(&part.id) {
            for element in &part.elements {
                let bounds = footprint(
                    element
                        .geometry
                        .bounds()
                        .expect("street furniture has bounds"),
                    instance.pose,
                );
                if !instance.id.contains('/')
                    && bounds[0].y < city::KERB + 1.8
                    && bounds[1].y > city::KERB + 0.01
                {
                    let p = instance.pose.translation;
                    let centre =
                        (p / city::PITCH).floor() * city::PITCH + DVec3::splat(city::PITCH / 2.0);
                    let axis = if (p.x - centre.x).abs() > (p.z - centre.z).abs() {
                        0
                    } else {
                        2
                    };
                    let clear = walking_bounds(&element.geometry, instance.pose, bounds)
                        .iter()
                        .map(|b| (b[axis] - centre[axis]).abs())
                        .fold(f64::INFINITY, f64::min)
                        - city::LOT / 2.0;
                    assert!(
                        clear >= 1.8,
                        "{}/{} leaves {clear:.3} m",
                        instance.id,
                        element.id
                    );
                }
                fittings.push((&instance.id, bounds));
            }
        }
        for element in part.elements.iter().filter(|el| {
            el.id.starts_with("stair-post-") || el.id == "stair-handrail" || el.id == "ramp-upstand"
        }) {
            fittings.push((
                &instance.id,
                footprint(
                    element
                        .geometry
                        .bounds()
                        .expect("a threshold fitting has bounds"),
                    instance.pose,
                ),
            ));
        }
        for joint in part.joints.iter().filter(|joint| !joint.closes.is_empty()) {
            let [start, end] = joint.kind.limits().expect("a door has travel limits");
            for element in part.elements.iter().filter(|el| {
                el.joint.as_ref() == Some(&joint.id) && el.collision != Collision::None
            }) {
                let shape = element.geometry.bounds().expect("a door leaf has bounds");
                // Sweep every slider and sample each 90-degree hinge in 3.75-degree increments.
                for n in 0..=24 {
                    let travel = start + (end - start) * f64::from(n) / 24.0;
                    let motion = joint
                        .frame
                        .compose(joint.kind.motion(travel))
                        .compose(joint.frame.inverse());
                    sweeps.push((
                        &instance.id,
                        footprint(shape, instance.pose.compose(motion)),
                    ));
                }
            }
        }
    }
    assert!(!sweeps.is_empty() && !fittings.is_empty());
    for (door, [low, high]) in sweeps {
        for (id, [min, max]) in &fittings {
            if high.y >= min.y && max.y >= low.y {
                let gap = (low - *max).max(*min - high).max(DVec3::ZERO);
                assert!(gap.x.hypot(gap.z) >= 1.5, "{id} within 1.5 m of {door}");
            }
        }
    }
}

#[test]
fn a_keeper_can_reach_the_working_side_of_every_tenant_counter() {
    let city = building(Scene::Metropolis).expect("seeded city");
    for room in city
        .rooms()
        .iter()
        .filter(|room| room.id.ends_with("/shop") || room.id.ends_with("/bar"))
    {
        let (tenant, kind) = room.id.rsplit_once('/').expect("tenant room prefix");
        let prefix = format!("{tenant}/ground/");
        let local = room.pose.inverse();
        let till = city
            .instance(&format!("{prefix}{kind}-till"))
            .expect("tenant till");
        let till = local.transform_point(till.pose.translation);
        let path = if kind == "bar" {
            vec![
                [0.9, 2.0],
                [0.9, 5.9],
                [8.7, 5.9],
                [8.7, till.z + 1.05],
                [till.x, till.z + 1.05],
            ]
        } else {
            let cross = till.z + 0.86;
            vec![
                [0.9, 2.0],
                [0.9, 2.45],
                [1.38, 2.45],
                [1.38, cross],
                [till.x + 0.83, cross],
                [till.x + 0.83, till.z - 0.72],
            ]
        };
        for &[x, z] in &path {
            assert!((0.30..=room.size[0] - 0.30).contains(&x));
            assert!((0.30..=room.size[2] - 0.30).contains(&z));
        }
        for placed in city
            .recipe()
            .instances
            .iter()
            .filter(|i| i.id.starts_with(&prefix))
        {
            let pose = local.compose(placed.pose);
            for el in &city
                .part(&placed.part)
                .expect("registered furniture")
                .elements
            {
                let Some(bounds) = el.geometry.bounds() else {
                    continue;
                };
                let [lo, hi] = footprint(bounds, pose);
                if hi.y < 0.02 || lo.y > 1.8 {
                    continue;
                }
                for leg in path.windows(2) {
                    let [a, b] = [leg[0], leg[1]].map(|[x, z]| DVec3::new(x, 0.0, z));
                    // Each leg follows one wall or crosses the aisle at right angles.
                    assert!((a.x - b.x).abs().min((a.z - b.z).abs()) < 1e-10);
                    let gap = (lo - a.max(b)).max(a.min(b) - hi).max(DVec3::ZERO);
                    assert!(
                        gap.x.hypot(gap.z) >= 0.30,
                        "{} route from {a} to {b} meets {}/{}",
                        room.id,
                        placed.id,
                        el.id
                    );
                }
            }
        }
    }
}
