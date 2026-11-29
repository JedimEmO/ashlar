//! Check the public route against the placed proxies, with both doors open.
use ashlar::{Building, InstanceCollider, Portal, Pose, collision_file::CollisionFile};
use ashlar_manifold::{ManifoldMesher, bake};
use ashlar_showcase::city::{self, Kind};
use glam::DVec3;

fn open_routes(b: &Building) -> (Vec<InstanceCollider>, Vec<Portal>) {
    let baked = bake(b, &[], &ManifoldMesher::default()).expect("the block bakes");
    let file = CollisionFile::from_baked(&baked).expect("a collision file");
    let mut proxies = file.colliders;
    for joint in file.joints {
        let [low, high] = joint.kind.limits().expect("a door has limits");
        let open = if low.abs() > high.abs() { low } else { high };
        proxies.extend(joint.colliders_at(open));
    }
    for i in &b.recipe().instances {
        let expected = if i.id.starts_with("light-panel-") {
            "room-000"
        } else if i.id.starts_with("light-strip-") {
            if i.id.ends_with("shop-3") {
                "stock"
            } else {
                "shop"
            }
        } else if i.id.starts_with("pendant-") {
            "bar"
        } else {
            continue;
        };
        let room = b
            .room_at(i.pose.translation)
            .expect("the lens is in a room");
        assert_eq!(room.id.rsplit('/').next(), Some(expected), "{}", i.id);
    }
    (proxies, baked.level(0).expect("full level").portals())
}

fn walk(base: Pose, colliders: &[InstanceCollider], path: &[[f64; 2]]) {
    for leg in path.windows(2) {
        let [a, b] = [leg[0], leg[1]].map(|[x, z]| base.transform_point(DVec3::new(x, 0.32, z)));
        for step in 0..=80 {
            let feet = a.lerp(b, f64::from(step) / 80.0);
            for proxy in colliders {
                let Some([low, high]) = proxy.solid.bounds() else {
                    continue;
                };
                if high.y <= feet.y + 0.01 || low.y >= feet.y + 1.76 {
                    continue;
                }
                let dx = (low.x - feet.x).max(feet.x - high.x).max(0.0);
                let dz = (low.z - feet.z).max(feet.z - high.z).max(0.0);
                assert!(
                    dx.hypot(dz) >= 0.225,
                    "{feet}: {}/{} obstructs the route",
                    proxy.instance,
                    proxy.element
                );
            }
        }
    }
}

#[test]
fn a_walker_fits_between_the_entrance_tenant_and_service_doors() {
    for kind in [Kind::Tower, Kind::Landmark, Kind::Tenement] {
        let b = city::tower_scene(kind).expect("a single city block");
        let (proxies, portals) = open_routes(&b);
        let base = b.instance("tower/000").expect("ground storey").pose;
        let tenant = b
            .rooms()
            .iter()
            .find(|r| r.id == "tower/shop" || r.id == "tower/bar")
            .expect("street tenant");
        let x = base.inverse().transform_point(tenant.pose.translation).x;
        let centre = match kind {
            Kind::Tower => 9.0,
            Kind::Landmark => 15.0,
            Kind::Tenement => 19.0,
        };
        let proxies: Vec<_> = proxies
            .into_iter()
            .filter(|p| {
                p.solid
                    .bounds()
                    .is_some_and(|[low, high]| low.y < 2.3 && high.y > 0.46)
            })
            .collect();
        for room in b
            .rooms()
            .iter()
            .filter(|r| r.group.as_deref() == Some("storey-0"))
        {
            for id in &room.portals {
                assert!(
                    portals.iter().any(|p| p.id == *id && p.storey == Some(0)),
                    "{} lacks {id}",
                    room.id
                );
            }
        }
        let path = [
            [centre, -2.0],
            [centre, 2.4],
            [x + 0.9, 2.4],
            [x + 0.9, 6.45],
        ];
        walk(base, &proxies, &path);
        let point = base.transform_point(DVec3::new(x + 0.9, 1.7, 6.45));
        assert_eq!(b.room_at(point).map(|r| &r.id), Some(&tenant.id));
        if kind == Kind::Tenement {
            walk(
                base,
                &proxies,
                &[
                    [x + 0.9, 6.45],
                    [x + 9.0, 6.45],
                    [x + 9.0, 1.50],
                    [x + 0.9, 1.50],
                    [x + 0.9, 2.4],
                ],
            );
        } else {
            walk(
                base,
                &proxies,
                &[[x + 0.9, 6.45], [x + 1.05, 8.9], [x + 1.05, 10.5]],
            );
            let point = base.transform_point(DVec3::new(x + 1.05, 1.7, 10.5));
            assert_eq!(b.room_at(point).map(|r| r.id.as_str()), Some("tower/stock"));
        }
        walk(base, &proxies, &[[centre, 2.4], [centre, 5.9]]);
    }
}

#[test]
fn the_market_lane_opens_into_a_shop_and_stockroom() {
    let blocks = city::district(7, &[vec![city::LotKind::Market]]).expect("market block");
    let b = &blocks[0].building;
    let shell = b
        .recipe()
        .instances
        .iter()
        .find(|i| i.part == "city:market-shop")
        .expect("market shop");
    let (proxies, portals) = open_routes(b);
    let base = shell.pose.compose(Pose::at([0.0, -0.32, 0.0]));
    walk(
        base,
        &proxies,
        &[[1.0, -1.0], [1.0, 2.1], [1.0, 7.6], [1.05, 10.5]],
    );
    let mut portal_ids = portals
        .into_iter()
        .filter(|p| p.instance == shell.id)
        .map(|p| p.id)
        .collect::<Vec<_>>();
    portal_ids.sort();
    assert_eq!(portal_ids, ["market-display", "market-entrance", "stock"]);
}
