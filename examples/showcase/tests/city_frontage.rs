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
        if matches!(
            part.id.as_str(),
            "city:cycle-rack"
                | "city:lamp"
                | "city:tram-stop"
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
                | "city:chiller-front"
        ) {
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
                    let clear = bounds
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
