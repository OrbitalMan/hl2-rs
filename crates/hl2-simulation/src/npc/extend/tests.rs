use super::*;
use crate::npc::tests::{cube, key, make_controller, pose, request, world};
use crate::physics::Physics;
use modkit_core::world_extension::{NavLadder, NavSpace};
use source_assets::navigation::Link;

/// A floor and a long wall with one doorway far to the side of the straight way across.
fn walled() -> Physics {
    Physics::new(&world(vec![
        cube(Vec3::new(-600., -600., -16.), Vec3::new(600., 600., 0.)),
        cube(Vec3::new(92., -600., 0.), Vec3::new(108., 224., 128.)),
        cube(Vec3::new(92., 288., 0.), Vec3::new(108., 600., 128.)),
    ]))
}

fn grid() -> Vec<Vec3> {
    let spots = (-1..=8).flat_map(|x| (-1..=8).map(move |y| (x, y)));
    spots
        .map(|(x, y)| Vec3::new(x as f32 * 56. - 40., y as f32 * 56. - 40., 0.))
        .chain([Vec3::new(64., 256., 0.), Vec3::new(136., 256., 0.)])
        .collect()
}

fn space(points: Vec<Vec3>) -> NavSpace {
    NavSpace {
        points,
        ..Default::default()
    }
}

fn built(physics: &Physics, controller: &mut Controller) -> (usize, usize) {
    for _ in 0..400 {
        controller.extend_graph(physics);
    }
    let (added, done) = controller.nav_extension().expect("points");
    assert!(done);
    added
}

#[test]
fn linked_points_route_through_a_doorway_and_dropping_them_restores_the_graph() {
    let physics = walled();
    let mut controller = make_controller(None);
    let target = Vec3::new(200., 0., 0.);
    let start = |controller: &mut Controller| {
        controller.request(key(1), request(target), pose(Vec3::ZERO), &physics, &[])
    };
    assert!(!matches!(start(&mut controller), GoalState::Moving));
    controller.set_nav_space(&space(grid()));
    let (nodes, links) = built(&physics, &mut controller);
    assert!(nodes > 50 && links > 100, "{nodes} nodes, {links} links");
    controller.forget(key(1));
    let mut controller = make_controller(None);
    controller.set_nav_space(&space(grid()));
    built(&physics, &mut controller);
    assert_eq!(start(&mut controller), GoalState::Moving);
    let route = &controller.snapshots()[0].route_feet;
    assert!(route.iter().any(|p| p.y > 224.), "{route:?}");
    let extension = controller.extension.as_ref().expect("points");
    // Routes far from the added nodes keep to the map's graph.
    assert!(!extension.covers(Vec3::new(5000., 0., 0.)));
    controller.set_nav_space(&space(Vec::new()));
    assert!(controller.nav_extension().is_none());
}

/// A bare floor needs few of the points offered on it, and routes still get around a wall.
#[test]
fn fill_points_stay_only_where_routes_need_them() {
    let physics = walled();
    let mut controller = make_controller(None);
    let fill = NavSpace {
        fill: grid(),
        ..Default::default()
    };
    controller.set_nav_space(&fill);
    let (nodes, _) = built(&physics, &mut controller);
    assert!(nodes < grid().len() / 3, "{nodes} nodes");
    // Nothing that was taken out split the rest.
    let graph = &controller.extension.as_ref().expect("fill").graph;
    let mut reached = std::collections::BTreeSet::from([0]);
    let mut open = vec![0];
    while let Some(from) = open.pop() {
        for l in graph.links.iter() {
            let other = [(l.source, l.destination), (l.destination, l.source)];
            for (_, to) in other.into_iter().filter(|&(a, _)| a == from) {
                if reached.insert(to) {
                    open.push(to);
                }
            }
        }
    }
    assert_eq!(reached.len(), graph.nodes.len());
    let target = Vec3::new(200., 0., 0.);
    let state = controller.request(key(1), request(target), pose(Vec3::ZERO), &physics, &[]);
    assert_eq!(state, GoalState::Moving);
    let route = &controller.snapshots()[0].route_feet;
    assert!(route.iter().any(|p| p.y > 224.), "{route:?}");
}

/// The ends of a ladder are linked to the floors around them, and only climbers go between.
#[test]
fn a_ladder_of_added_space_is_routed_up_by_climbers_alone() {
    let physics = Physics::new(&world(vec![
        cube(Vec3::new(-600., -600., -16.), Vec3::new(600., 600., 0.)),
        cube(Vec3::new(100., -600., 112.), Vec3::new(600., 600., 128.)),
    ]));
    let below = (-4..=1).map(|x| Vec3::new(x as f32 * 56., 0., 0.));
    let above = (0..=4).map(|x| Vec3::new(160. + x as f32 * 56., 0., 128.));
    let ladder = NavLadder {
        foot: Vec3::new(72., 0., 0.),
        head: Vec3::new(72., 0., 130.),
        exit: Vec3::new(140., 0., 128.),
        yaw: 0.,
    };
    let space = NavSpace {
        points: below.chain(above).collect(),
        ladders: vec![ladder],
        ..Default::default()
    };
    let mut controller = make_controller(None);
    controller.set_nav_space(&space);
    built(&physics, &mut controller);
    let graph = &controller.extension.as_ref().expect("ladder").graph;
    let climbing = graph
        .links
        .iter()
        .filter(|l| l.accepted_move_types[0] == 0x80);
    assert_eq!(climbing.count(), 2);
    let walked = |end: usize| {
        let climbs = |l: &&Link| l.accepted_move_types[0] == 1;
        let ends = graph.links.iter().filter(climbs);
        ends.filter(|l| l.source == end || l.destination == end)
            .count()
    };
    let ends: Vec<usize> = (0..graph.nodes.len())
        .filter(|&n| graph.nodes[n].node_type == 4)
        .collect();
    assert_eq!(ends.len(), 3);
    assert!(walked(ends[0]) > 0 && walked(ends[2]) > 0, "{graph:?}");
    assert_eq!(walked(ends[1]), 0);
}

/// A climber goes down a ladder of added space as it goes up it.
#[test]
fn a_climber_goes_down_an_added_ladder() {
    let physics = Physics::new(&world(vec![
        cube(Vec3::new(-600., -600., -16.), Vec3::new(600., 600., 0.)),
        cube(Vec3::new(100., -600., 112.), Vec3::new(600., 600., 128.)),
    ]));
    let below = (-4..=1).map(|x| Vec3::new(x as f32 * 56., 0., 0.));
    let above = (0..=4).map(|x| Vec3::new(160. + x as f32 * 56., 0., 128.));
    let ladder = NavLadder {
        foot: Vec3::new(72., 0., 0.),
        head: Vec3::new(72., 0., 130.),
        exit: Vec3::new(140., 0., 128.),
        yaw: 0.,
    };
    for (from, to) in [
        (Vec3::new(-200., 0., 0.), Vec3::new(330., 0., 128.)),
        (Vec3::new(330., 0., 128.), Vec3::new(-200., 0., 0.)),
    ] {
        let mut controller = make_controller(None);
        controller.set_climbers(&[modkit_core::world_extension::NavClimber {
            entity: 7,
            up: "up".to_owned(),
            down: "down".to_owned(),
            speed: 60.,
        }]);
        controller.set_nav_space(&NavSpace {
            points: below.clone().chain(above.clone()).collect(),
            ladders: vec![ladder],
            ..Default::default()
        });
        built(&physics, &mut controller);
        let state = controller.request(key(1), request(to), pose(from), &physics, &[]);
        let mut feet = from;
        for _ in 0..1500 {
            let updates = controller.tick(&physics, &[pose(feet)], &[], 0.02, false);
            let Some(update) = updates.last() else { break };
            feet = update.feet;
        }
        assert!(
            feet.distance(to) < 20.,
            "{from} to {to}: {state:?} at {feet}"
        );
    }
}

#[test]
fn what_hangs_on_a_door_is_left_out_of_links_with_it() {
    let entity = |pairs: [(&str, &str); 2]| modkit_core::Entity {
        properties: pairs.map(|(k, v)| (k.to_owned(), v.to_owned())).to_vec(),
    };
    let mut map = world(Vec::new());
    map.entities = vec![
        entity([("classname", "prop_door_rotating"), ("targetname", "door")]),
        entity([("classname", "func_breakable"), ("parentname", "door")]),
        entity([("classname", "func_breakable"), ("parentname", "cart")]),
    ];
    let mut controller = make_controller(None);
    controller.set_doors(&map);
    assert_eq!(controller.doors.with_parts(), [0, 1]);
    // It is met as the door is: what opens with it is walked up to, what stays is walked around.
    let opens = |controller: &super::Controller| [0, 1, 2].map(|id| controller.doors.will_open(id));
    assert_eq!(opens(&controller), [true, true, false]);
    controller.see_doors(|door| door == 0);
    assert_eq!(opens(&controller), [false; 3]);
}

/// A stair climbed from its side is one step high at one tread and two at the next: it is taken
/// down only, while the flight itself is walked both ways.
#[test]
fn a_lip_beside_stairs_is_only_walked_down() {
    let mut solids = vec![
        cube(Vec3::new(-600., -600., -16.), Vec3::new(600., 600., 0.)),
        // The floor beside the stairs, at their top.
        cube(Vec3::new(-200., -200., 0.), Vec3::new(300., 0., 64.)),
    ];
    for n in 0..8 {
        let (x, top) = (n as f32 * 12., (n + 1) as f32 * 8.);
        solids.push(cube(Vec3::new(x, 0., 0.), Vec3::new(x + 12., 48., top)));
    }
    solids.push(cube(Vec3::new(96., 0., 0.), Vec3::new(300., 48., 64.)));
    let physics = Physics::new(&world(solids));
    // Where a hull stands there: on the highest tread under it.
    let stair = [-40., 20., 44., 68., 128.].map(|x: f32| {
        let top = (((x + 15.) / 12.).floor() + 1.).clamp(0., 8.) * 8.;
        Vec3::new(x, 24., top)
    });
    let beside = Vec3::new(56., -40., 64.);
    let mut controller = make_controller(None);
    controller.set_nav_space(&space(stair.into_iter().chain([beside]).collect()));
    built(&physics, &mut controller);
    let added = controller.nav_added().expect("points");
    assert!(
        added.nodes.iter().all(|&(_, reached)| !reached),
        "no map node"
    );
    let graph = &controller.extension.as_ref().expect("points").graph;
    let landing = graph
        .nodes
        .iter()
        .position(|n| n.origin.distance(beside) < 8.)
        .expect("the floor's node");
    let off = |l: &&Link| l.source == landing || l.destination == landing;
    let sideways: Vec<_> = graph.links.iter().filter(off).collect();
    let lower = sideways.iter().filter(|l| {
        let other = l.source + l.destination - landing;
        graph.nodes[other].origin.z < beside.z - 4.
    });
    let lower: Vec<_> = lower.collect();
    assert!(!lower.is_empty(), "{sideways:?}");
    for link in lower {
        assert_eq!(link.source, landing, "{link:?}");
        assert_eq!(link.accepted_move_types[0], 1 | 0x40, "{link:?}");
    }
    let along = |l: &&Link| l.source != landing && l.destination != landing;
    let flight = graph.links.iter().filter(along);
    assert!(flight.clone().count() >= 4);
    assert!(
        flight.clone().all(|l| l.accepted_move_types[0] == 1),
        "{graph:?}"
    );
}
