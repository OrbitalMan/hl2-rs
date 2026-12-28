//! Where characters may walk in what a building adds. Points by its doors and openings and at
//! the ends of its stairs are always wanted; points on its floors, in its doorways and along its
//! stairs only where routes would miss them. The game drops each to the ground, keeps those a
//! character fits at and links them into the map's node graph.

use crate::Catalog;
use crate::geometry::Facing;
use crate::plan::{Building, PlacedLink, Room, Storey};
use crate::wall::sides::Hole;
use glam::{Vec2, Vec3};
use modkit_core::world_extension::NavSpace;

/// Between floor points: under twice a character's width, so none misses a doorway by much.
const APART: f32 = 56.;
/// From a wall to the first floor point.
const INSET: f32 = 20.;
/// How far either side of an opening its points stand.
pub(crate) const APPROACH: f32 = 40.;
/// Where a route leaves a facade for the map's own ground.
const OUTDOORS: [f32; 2] = [40., 120.];

/// An opening this far over the floor inside is a window: higher than anyone steps.
const SILL: f32 = 18.;

/// A facade opening: the facing of its wall, the planes of its two sides and its hole.
pub(crate) type Opening = (Facing, (f32, f32), Hole);

pub(crate) fn points(
    building: &Building,
    openings: &[Opening],
    catalog: &Catalog,
    nav: &mut NavSpace,
) {
    for (s, storey) in building.storeys.iter().enumerate() {
        floors(storey, &mut nav.fill);
        doors(storey, nav);
        if let Some(above) = building.storeys.get(s + 1) {
            for link in storey.links.iter().filter(|link| !link.ladder) {
                stairs(link, (storey, above), catalog, nav);
            }
        }
    }
    for &opening in openings {
        through(opening, building, nav);
    }
    for flight in building.facades.iter().flat_map(|facade| &facade.stairs) {
        nav.fill.extend(flight.tops());
        nav.points.extend(flight.approach());
    }
}

/// From `low` to `high` at most [`APART`] apart, both ends included.
fn spread(low: f32, high: f32) -> impl Iterator<Item = f32> {
    let (low, high) = match high - low > INSET * 2. {
        true => (low + INSET, high - INSET),
        false => ((low + high) / 2., (low + high) / 2.),
    };
    let steps = ((high - low) / APART).ceil().max(0.) as usize;
    (0..=steps).map(move |n| low + (high - low) * n as f32 / steps.max(1) as f32)
}

/// A grid over each room's floor, from its middle out.
fn floors(storey: &Storey, points: &mut Vec<Vec3>) {
    for room in &storey.rooms {
        let first = points.len();
        for x in spread(room.min[0], room.max[0]) {
            let column = spread(room.min[1], room.max[1]);
            let floor = |y| room.lining.floor_at(Vec2::new(x, y), storey.floor);
            let column = column.filter(|y| {
                let mut basins = room.basins.iter();
                !basins.any(|basin| basin.takes(Vec2::new(x, *y)))
            });
            points.extend(column.map(|y| Vec3::new(x, y, floor(y))));
        }
        let middle = (Vec2::from(room.min) + Vec2::from(room.max)) / 2.;
        let out = |p: &Vec3| p.truncate().distance_squared(middle);
        points[first..].sort_by(|a, b| out(a).total_cmp(&out(b)));
    }
}

fn doors(storey: &Storey, nav: &mut NavSpace) {
    for door in &storey.doors {
        let gap = door.gap();
        let middle = ((gap.min + gap.max) / 2.).with_z(gap.min.z);
        let mut across = Vec3::ZERO;
        let axis = door.outward.axis;
        across[axis] = (gap.max[axis] - gap.min[axis]) / 2. + APPROACH;
        // Along the way through it, which may go aslant.
        let along = |mut p: Vec3| {
            p[1 - axis] = door.placed.hole().centre(p[axis]);
            p
        };
        nav.points
            .extend([middle - across, middle + across].map(along));
        nav.fill.push(along(middle));
    }
}

/// Points either side of a facade opening, and out on the ground before it. Inside, a window's
/// point is on the floor under it.
pub(crate) fn through((facing, depth, hole): Opening, building: &Building, nav: &mut NavSpace) {
    let (inner, face) = match facing.sign > 0. {
        true => depth,
        false => (depth.1, depth.0),
    };
    let at = |hole: Hole, plane: f32| {
        let mut point = Vec3::ZERO;
        let (a, b) = facing.tangents();
        (point[a], point[b]) = (hole.centre(plane), hole.rect.min.y);
        point[facing.axis] = plane;
        point
    };
    let inside = |hole: Hole| {
        let point = at(hole, inner - facing.sign * APPROACH);
        point.with_z(floor_under(building, point))
    };
    // Nobody walks through a window, aslant or not: its points are straight before it.
    let hole = match hole.rect.min.y - inside(hole).z > SILL {
        true => Hole {
            splay: None,
            ..hole
        },
        false => hole,
    };
    nav.points.push(inside(hole));
    nav.fill.push(at(hole, (inner + face) / 2.));
    let out = OUTDOORS.map(|out| at(hole, face + facing.sign * out));
    nav.points.extend(out);
}

/// The floor under `point` of the room it is in, or its own height outside them.
pub(crate) fn floor_under(building: &Building, point: Vec3) -> f32 {
    let at = point.truncate();
    let rooms = building.storeys.iter();
    rooms
        .flat_map(|s| s.rooms.iter().map(move |room| (room, s.floor)))
        .filter(|(r, _)| at.cmpge(r.min.into()).all() && at.cmple(r.max.into()).all())
        .map(|(r, floor)| r.lining.floor_at(at, floor))
        .filter(|&floor| floor <= point.z + 1.)
        .max_by(f32::total_cmp)
        .unwrap_or(point.z)
}

/// Every other step of the flight from `foot` to `arrive`, and where it starts and ends.
fn stairs(
    link: &PlacedLink,
    (storey, above): (&Storey, &Storey),
    catalog: &Catalog,
    nav: &mut NavSpace,
) {
    let origin = Vec2::new(link.origin[0], link.origin[1]);
    let holds =
        |room: &&Room| origin.cmpge(room.min.into()).all() && origin.cmple(room.max.into()).all();
    // Only what the building has room for is built.
    let (Some(kit), Some(room)) = (catalog.stairs(&link.link), storey.rooms.iter().find(holds))
    else {
        return;
    };
    let upper = above.rooms.iter().find(holds);
    let upper = upper.map(|r| (&r.lining, r.min.into(), r.max.into()));
    let (foot, arrive) =
        crate::links::floors(link, (&room.lining, storey.floor), upper, above.floor);
    let rise = arrive - foot;
    let steps = (rise / kit.max_rise).ceil().max(1.) as usize;
    let (sin, cos) = link.yaw.to_radians().sin_cos();
    let forward = Vec2::new(cos.round(), sin.round());
    let at = |along: f32, z: f32| (origin + forward * along).extend(z);
    let length = steps as f32 * kit.tread;
    nav.points.push(at(-INSET, foot));
    nav.fill.extend((0..steps).step_by(2).map(|n| {
        let z = foot + rise * (n + 1) as f32 / steps as f32;
        at((n as f32 + 0.5) * kit.tread, z)
    }));
    nav.points.extend([
        at(length + INSET, arrive),
        at(length + APPROACH * 2., arrive),
    ]);
}
