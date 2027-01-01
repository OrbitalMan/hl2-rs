//! Which lights can shine on a face at all, found once for all its texels. Nothing that any texel
//! would get is left out.

use super::Gather;
use super::lights::Light;
use super::scene::Scene;
use crate::geometry::Aabb;
use glam::Vec3;

/// How far off its face a texel's points may lie.
const OFF: f32 = 2.;

/// Where the texels of a face are.
pub(super) struct Extent {
    /// The face itself, and the room its texels' points take.
    pub(super) face: Aabb,
    pub(super) bounds: Aabb,
    /// Of a flat one: a point of it and its normal.
    pub(super) plane: Option<(Vec3, Vec3)>,
}

impl Extent {
    pub(super) fn new(face: Aabb, plane: Option<(Vec3, Vec3)>) -> Self {
        let bounds = face.expanded(OFF);
        Self {
            face,
            bounds,
            plane,
        }
    }
}

/// All ways from a box to a point, or to the sky: the box as it moves and shrinks (or grows) by
/// these much for its low and high corner, up to `end` times.
pub(super) struct Shaft {
    from: Aabb,
    low: Vec3,
    high: Vec3,
    end: f32,
}

impl Shaft {
    pub(super) fn to_point(from: Aabb, to: Vec3) -> Self {
        Self {
            from,
            low: to - from.min,
            high: to - from.max,
            end: 1.,
        }
    }

    /// As far as `end` along a way that may be off by `spread`.
    pub(super) fn along(from: Aabb, way: Vec3, (spread, end): (f32, f32)) -> Self {
        Self {
            from,
            low: way - spread,
            high: way + spread,
            end,
        }
    }

    pub(super) fn meets(&self, b: Aabb) -> bool {
        let (mut enter, mut exit) = (0f32, self.end);
        // `by` times t is at most `room`.
        let mut hold = |by: f32, room: f32| {
            if by > 0. {
                exit = exit.min(room / by);
            } else if by < 0. {
                enter = enter.max(room / by);
            } else if room < 0. {
                exit = -1.;
            }
        };
        for axis in 0..3 {
            hold(self.low[axis], b.max[axis] - self.from.min[axis]);
            hold(-self.high[axis], self.from.max[axis] - b.min[axis]);
        }
        enter <= exit
    }
}

/// How many solids are tried as the one that shades a face.
const TRIES: usize = 3;

impl Gather<'_> {
    /// The lights that may shine on a face, were nothing in the way.
    pub(super) fn lights_at(&self, place: &Extent) -> Vec<&Light> {
        let lights = self.lights.iter();
        lights.filter(|light| light.may_reach(place)).collect()
    }

    /// The same of those that can be switched.
    pub(super) fn switched_at(&self, place: &Extent) -> Vec<&Light> {
        let lights = self.switched.iter();
        lights.filter(|light| light.may_reach(place)).collect()
    }

    /// Whether one solid alone keeps a light from a whole face. The shadow of a convex solid is
    /// convex: a box with all its corners in it has no point outside.
    pub(super) fn hidden(&self, light: &Light, place: &Extent) -> bool {
        self.scene.hides(light, place)
    }
}

impl Scene<'_> {
    /// The same of what stands in this scene.
    pub(super) fn hides(&self, light: &Light, place: &Extent) -> bool {
        if light.is_sun() {
            return false;
        }
        let Aabb { min, max } = place.bounds;
        let corner = |n: usize| {
            let high = glam::BVec3::new(n & 1 > 0, n & 2 > 0, n & 4 > 0);
            Vec3::select(high, max, min)
        };
        let mut from = (min + max) / 2.;
        for _ in 0..TRIES {
            let Some(solid) = self.between(from, light.origin) else {
                return false;
            };
            let shaded = |p: &Vec3| self.is_between(solid, *p, light.origin);
            match (0..8).map(corner).find(|p| !shaded(p)) {
                // What shades this one may shade them all.
                Some(p) => from = p,
                None => return true,
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(at: [f32; 3], half: f32) -> Aabb {
        let at = Vec3::from(at);
        Aabb {
            min: at - half,
            max: at + half,
        }
    }

    #[test]
    fn a_shaft_meets_what_any_of_its_rays_does_and_no_box_beside_it() {
        let from = cube([0.; 3], 16.);
        let shaft = Shaft::to_point(from, Vec3::new(256., 256., 0.));
        assert!(shaft.meets(cube([128., 128., 0.], 4.)));
        assert!(shaft.meets(cube([128., 140., 0.], 4.)), "it is wide there");
        // In the box around the two, and beside every ray.
        assert!(!shaft.meets(cube([200., 40., 0.], 16.)));
        assert!(!shaft.meets(cube([300., 300., 0.], 16.)), "behind the lamp");
        // Every ray that meets a box lies in a shaft that does.
        for n in 0..4000 {
            let part = |k: usize| ((n * k) as f32 * 0.618_034).fract() * 2. - 1.;
            let p = Vec3::new(part(1), part(3), part(7)) * 16.;
            let b = cube([part(11) * 200., part(13) * 200., part(17) * 200.], 12.);
            let way = Vec3::new(256., 256., 0.) - p;
            let met = b.ray_entry(p, way.normalize(), way.length()).is_some();
            assert!(!met || shaft.meets(b), "{p} {b:?}");
        }
    }

    #[test]
    fn only_a_solid_that_shades_a_whole_face_hides_its_lamp() {
        let wall = |half: f32| {
            let mut world = modkit_core::World::default();
            let wall = Aabb {
                min: Vec3::new(-half, -half, 60.),
                max: Vec3::new(half, half, 68.),
            };
            world.brushes.push(wall.brush(1));
            world
        };
        let keys = [
            ("classname", "light"),
            ("origin", "0 0 128"),
            ("_light", "255 255 255 255"),
            ("_fifty_percent_distance", "128"),
        ];
        let entity = modkit_core::Entity {
            properties: keys.map(|(k, v)| (k.to_owned(), v.to_owned())).into(),
        };
        let floor = Aabb {
            min: Vec3::new(-64., -64., 0.),
            max: Vec3::new(64., 64., 0.),
        };
        let floor = Extent::new(floor, Some((Vec3::ZERO, Vec3::Z)));
        // The wall is half way: its shadow is twice as wide.
        for (half, hides) in [(40., true), (24., false)] {
            let mut world = wall(half);
            world.entities.push(entity.clone());
            let props = crate::bake::props::Props::new(&world, &crate::NO_MODELS);
            let shape = super::super::scene::Shape::of(&world);
            let (lights, sky) = super::super::lights::all(&world, 0);
            let gather = Gather {
                crew: Default::default(),
                sheet: None,
                gives: Vec::new(),
                anew: Default::default(),
                scene: super::super::Scene::new(&world, (&shape, &props), &[]),
                slots: &[],
                lights,
                switched: Vec::new(),
                sky,
                looks: Vec::new(),
            };
            let [lamp] = gather.lights_at(&floor)[..] else {
                panic!("one lamp reaches the floor");
            };
            assert_eq!(gather.hidden(lamp, &floor), hides, "{half}");
        }
    }

    #[test]
    fn a_shaft_to_the_sky_widens_with_its_spread() {
        let up = |spread| Shaft::along(cube([0.; 3], 16.), Vec3::Z, (spread, 1e5));
        let beside = cube([100., 0., 1000.], 8.);
        assert!(!up(0.).meets(beside) && up(0.1).meets(beside));
        assert!(!up(0.1).meets(cube([0., 0., -100.], 8.)));
    }
}
