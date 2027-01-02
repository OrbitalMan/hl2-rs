//! Loose bodies that touch somebody's hull. The solver leaves resting contacts overlapping by up to
//! 0.04 units and removes more over some steps, where retail's keep a gap: taken as solid, a suitcase
//! leaning on somebody, or a box he walks along, would hold him.
use super::Physics;
use glam::Vec3;
use modkit_core::{Brush, Plane};
use rapier3d::prelude::Collider;

/// How deep a loose body may press into a hull that only touches it. Somebody who walks into the
/// corner between a wall and a box that stands at another one gets it up to 0.45 units deep.
const TOUCH: f32 = 0.5;

/// A hull smaller by a touch on every side, as far as it is that thick: what lies in this lies in
/// the hull.
pub(crate) fn core(mins: Vec3, maxs: Vec3) -> (Vec3, Vec3) {
    let inset = ((maxs - mins) * 0.5).min(Vec3::splat(TOUCH));
    (mins + inset, maxs - inset)
}

/// The shortest way out of a body for a hull that it touches.
pub(super) fn way_out(body: &Brush, mins: Vec3, maxs: Vec3) -> Vec3 {
    let outside = |plane: &Plane| {
        let nearest = Vec3::select(plane.normal.cmpge(Vec3::ZERO), mins, maxs);
        plane.normal.dot(nearest) - plane.distance
    };
    let planes = body.planes.iter().map(|plane| (outside(plane), plane));
    let least = planes.max_by(|a, b| a.0.total_cmp(&b.0));
    least.map_or(Vec3::ZERO, |(_, plane)| plane.normal)
}

/// Whether somebody who goes this `way` presses what he touches deeper into himself, until it
/// would hold him, when `out` is the shortest way out of it. Who only falls or climbs beside a
/// box does not, however it leans.
pub(super) fn goes_deeper(way: Vec3, out: Vec3) -> bool {
    let wall = out.z.abs() < 0.7;
    let way = if wall { way.with_z(0.) } else { way };
    way.dot(out) < -0.02 * way.length()
}

impl Physics {
    /// Whether a contact can push the collider's body away.
    pub(crate) fn is_loose(&self, collider: &Collider) -> bool {
        collider
            .parent()
            .is_some_and(|body| self.bodies[body].is_dynamic())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{pose, SCALE};
    use glam::Quat;
    use modkit_core::movement::{CollisionWorld, HULL_MAXS, HULL_MINS};
    use rapier3d::prelude::{ColliderBuilder, RigidBodyBuilder};

    /// A loose box of 32 units whose near side is this deep in a hull at the origin. It leans
    /// away from there by so many degrees, about its near bottom edge.
    fn leaning_box(deep: f32, by: f32) -> Physics {
        let mut physics = Physics::default();
        let edge = Vec3::new(16. - deep, 0., 20.);
        let turn = Quat::from_rotation_y(by.to_radians());
        let at = edge + turn * Vec3::new(16., 0., 16.);
        let body = RigidBodyBuilder::dynamic().pose(pose(at, turn));
        let body = physics.bodies.insert(body);
        let shape = ColliderBuilder::cuboid(16. * SCALE, 16. * SCALE, 16. * SCALE);
        (physics.colliders).insert_with_parent(shape, body, &mut physics.bodies);
        physics.refresh_queries();
        physics
    }

    fn box_ahead(deep: f32) -> Physics {
        leaning_box(deep, 0.)
    }

    #[test]
    fn who_falls_beside_a_leaning_box_that_touches_him_is_not_held_up() {
        for by in [0., 0.01, 0.5, 2., 5.] {
            let physics = leaning_box(0.2, by);
            let go = |way: Vec3| physics.trace_hull(Vec3::ZERO, way, HULL_MINS, HULL_MAXS);
            for way in [Vec3::Z * -2., Vec3::Z * 2.] {
                assert_eq!(go(way).fraction, 1., "{by} {way}");
            }
            let into = go(Vec3::new(2., 0., -0.1));
            assert!(
                into.fraction == 0. && into.normal.x < -0.9,
                "{by}: {into:?}"
            );
        }
    }

    #[test]
    fn a_loose_box_that_touches_somebody_stops_him_only_on_the_way_deeper() {
        for deep in [0.1, 0.3, 0.45] {
            let physics = box_ahead(deep);
            let walk = |way: Vec3| physics.trace_hull(Vec3::ZERO, way, HULL_MINS, HULL_MAXS);
            assert!(!walk(Vec3::ZERO).start_solid, "{deep}");
            let into = walk(Vec3::new(2., 1., 0.));
            assert_eq!((into.fraction, into.normal), (0., -Vec3::X), "{deep}");
            for way in [-Vec3::X, Vec3::Y, Vec3::new(-1., 1., 0.)] {
                let free = walk(way * 2.);
                assert!(
                    !free.start_solid && free.fraction == 1.,
                    "{deep} {way}: {free:?}"
                );
            }
        }
    }

    #[test]
    fn a_loose_box_deep_in_somebody_still_holds_him() {
        let stays = box_ahead(0.7).trace_hull(Vec3::ZERO, Vec3::ZERO, HULL_MINS, HULL_MAXS);
        assert!(stays.start_solid);
    }
}
