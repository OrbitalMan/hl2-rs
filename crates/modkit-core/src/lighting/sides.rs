//! The light of a flat model that moves, such as a door, side by side. The engine lights a model
//! at one point, and that of a closed door lies in its frame or on the floor under it. Here each
//! side gets what comes to the places right before it, by their height, wherever the model is.
use super::{KeptLight, LightingData, StyleMark, CUBE_AXES};
use crate::world_extension::{AmbientVolume, ModelAmbient, Sides, VerticalLight};
use glam::{Quat, Vec3};

/// How far before a side its places may be: the first that is open.
const BEFORE: [f32; 5] = [2., 6., 12., 20., 32.];
/// Where across a side they are, in shares of its half size from its middle.
const ACROSS: [f32; 2] = [-0.5, 0.5];
/// At how many heights, the lowest and the highest this share of its half size from its middle.
const HEIGHTS: usize = 6;
const ENDS: f32 = 0.92;
/// How far, in units and in degrees, it moves before its light is made anew on the way.
const MOVES: f32 = 4.;
const TURNS: f32 = 8.;
/// How far from where its own light was baked nothing of it is left. Close to there it is the better
/// one: a room's samples are too far apart for a lamp right before the model.
const OWN_MOVES: f32 = 48.;
const OWN_TURNS: f32 = 60.;

/// The light around: of the map's own, of rooms that have samples, and what each style is worth,
/// those past the map's own numbers too.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    pub data: &'a LightingData,
    pub volumes: &'a [AmbientVolume],
    pub value: &'a dyn Fn(u16) -> f32,
}

/// A place before a side, and the light that comes to it outside of volumes.
#[derive(Clone, Debug)]
struct Place {
    point: Vec3,
    /// `None` in an ambient volume.
    map: Option<KeptLight>,
}

/// The places before a side, from the lowest height to the highest.
type Column = [Vec<Place>; HEIGHTS];

/// What a side gets: surfaces that face out of it, up and down, at its brightest height, and how
/// much of that there is at evenly spaced ones.
#[derive(Clone, Copy, Debug, Default)]
struct Lit {
    ways: [Vec3; 3],
    levels: [f32; 12],
}

/// The light of both sides where the model stands, kept until it moves or a light style changes.
#[derive(Clone, Debug)]
pub struct SideLight {
    pose: (Vec3, Quat),
    middle: Vec3,
    /// Straight out of its first side.
    out: Vec3,
    /// The lowest height with a place, and how far apart the levels are.
    base: f32,
    step: f32,
    places: [Column; 2],
    lit: [Lit; 2],
    mark: StyleMark,
    /// The styles in the volumes and in its own light, with what each was worth.
    styles: Vec<(u16, f32)>,
    own: Option<Own>,
}

/// The light baked for the model where it stands at first.
#[derive(Clone, Debug)]
struct Own {
    light: ModelAmbient,
    /// Straight out of its first side there.
    out: Vec3,
    /// How much of it holds where the model is.
    share: f32,
}

impl SideLight {
    /// Of a model with this `own` light and these `sides` at `pose`.
    pub fn new(
        around: Around<'_>,
        (own, sides): (&ModelAmbient, &Sides),
        pose: (Vec3, Quat),
    ) -> Self {
        let (origin, turn) = pose;
        let half = (sides.max - sides.min) * 0.5;
        let middle = origin + turn * ((sides.min + sides.max) * 0.5);
        let (thick, across) = match half.x <= half.y {
            true => (Vec3::X * half.x, Vec3::Y * half.y),
            false => (Vec3::Y * half.y, Vec3::X * half.x),
        };
        let (face, across, up) = (turn * thick, turn * across, turn * Vec3::Z * half.z);
        let out = (turn * thick).normalize_or(turn * Vec3::X);
        let places = [1., -1.].map(|side| {
            std::array::from_fn(|height| {
                let up = up * (2. * height as f32 / (HEIGHTS - 1) as f32 - 1.) * ENDS;
                let on = ACROSS.map(|a| middle + face * side + across * a + up);
                let before = on.iter().filter_map(|on| {
                    let mut places = BEFORE.iter().map(|far| on + out * side * far);
                    places.find_map(|p| Place::at(p, around))
                });
                before.collect()
            })
        });
        let high = half.z * ENDS;
        let mut light = Self {
            pose,
            middle,
            out,
            base: middle.z - high,
            step: 2. * high / 11.,
            places,
            lit: Default::default(),
            mark: StyleMark::default(),
            styles: Vec::new(),
            own: Own::at(pose, (own, sides), thick),
        };
        light.find_styles(around.volumes);
        light.gather(around);
        light
    }

    /// Whether it is still the light of the model at `pose`: on the way a little further on too,
    /// and once it has `stopped` for that place alone.
    pub fn holds(&self, pose: (Vec3, Quat), stopped: bool) -> bool {
        // `angle_between` of equal rotations is not quite 0.
        let (far, turned) = match stopped {
            true => (0.1, 0.1),
            false => (MOVES, TURNS),
        };
        self.pose.0.distance_squared(pose.0) <= far * far
            && self.pose.1.angle_between(pose.1).to_degrees() <= turned
    }

    fn places(&self) -> impl Iterator<Item = &Place> {
        self.places.iter().flatten().flatten()
    }

    /// Whether a side is lit by an ambient volume, whose samples have the switched lamps in them.
    pub fn in_volume(&self) -> bool {
        self.places().any(|place| place.map.is_none())
    }

    /// The light now: a cube, and how it goes by height on the side that `eye` sees. The other
    /// side may go another way, but is seen only from there.
    pub fn now(&mut self, around: Around<'_>, eye: Vec3) -> ([Vec3; 6], VerticalLight) {
        let other = |(style, was): &(u16, f32)| (around.value)(*style) != *was;
        if around.data.styles.changed_since(self.mark) || self.styles.iter().any(other) {
            self.gather(around);
        }
        let [front, back] = self.lit;
        let cube = std::array::from_fn(|k| match CUBE_AXES[k] {
            Vec3::Z => (front.ways[1] + back.ways[1]) * 0.5,
            Vec3::NEG_Z => (front.ways[2] + back.ways[2]) * 0.5,
            axis => {
                // Only what is nearly at right angles to both sides, the edges, gets of both.
                let to_front = (0.5 + 2. * axis.dot(self.out)).clamp(0., 1.);
                back.ways[0].lerp(front.ways[0], to_front)
            }
        });
        let seen = self.lit[usize::from((eye - self.middle).dot(self.out) < 0.)];
        let (base, step, levels) = (self.base, self.step, seen.levels);
        (cube, VerticalLight { base, step, levels })
    }

    fn find_styles(&mut self, volumes: &[AmbientVolume]) {
        let places = self.places().filter(|p| p.map.is_none());
        let rooms = places.filter_map(|place| AmbientVolume::around(volumes, place.point));
        let samples = rooms.flat_map(|room| &room.samples);
        let lit = samples.map(|(_, sample)| sample);
        let lit = lit.chain(self.own.as_ref().map(|own| &own.light));
        let styles = lit.flat_map(|lit| lit.styles.iter().map(|(style, _)| *style));
        let styles: std::collections::BTreeSet<u16> = styles.collect();
        self.styles = styles.into_iter().map(|style| (style, 0.)).collect();
    }

    fn gather(&mut self, around: Around<'_>) {
        self.mark = around.data.styles.mark(u64::MAX);
        for (style, value) in &mut self.styles {
            *value = (around.value)(*style);
        }
        let out = self.out;
        let [front, back] = &mut self.places;
        let (front, back) = (Lit::of(front, out, around), Lit::of(back, -out, around));
        // A side with no open place before it is not seen: it takes the light of the other.
        let front = front.or(back).unwrap_or_default();
        self.lit = [front, back.unwrap_or(front)];
        if let Some(own) = &self.own {
            let ambient = own.light.shown(around.value);
            for (lit, side) in self.lit.iter_mut().zip([1., -1.]) {
                lit.toward(ambient, own.out * side, own.share);
            }
        }
    }
}

impl Own {
    /// `None` without one, or too far from it. `thick` is across the sides, in the model's space.
    fn at(pose: (Vec3, Quat), (own, sides): (&ModelAmbient, &Sides), thick: Vec3) -> Option<Self> {
        let (place, turn) = sides.first?;
        let turned = turn.angle_between(pose.1).to_degrees() / OWN_TURNS;
        let share = 1. - turned.max(place.distance(pose.0) / OWN_MOVES);
        (share > 0.).then(|| Self {
            light: own.clone(),
            out: turn * thick.normalize_or(Vec3::X),
            share,
        })
    }
}

impl Lit {
    /// Goes over to the light of a cube, the same at every height, on a side that faces `out`.
    fn toward(&mut self, ambient: [Vec3; 6], out: Vec3, share: f32) {
        let light = super::LightState {
            ambient,
            ..Default::default()
        };
        for (way, axis) in self.ways.iter_mut().zip([out, Vec3::Z, Vec3::NEG_Z]) {
            *way = way.lerp(light.ambient_light(axis), share);
        }
        for level in &mut self.levels {
            *level += (1. - *level) * share;
        }
    }

    /// `None` where no place before the side is open.
    fn of(places: &mut Column, out: Vec3, around: Around<'_>) -> Option<Self> {
        let ways = [out, Vec3::Z, Vec3::NEG_Z];
        let heights = places.each_mut().map(|places| {
            let count = places.len() as f32;
            let lit = places.iter_mut().map(|place| place.light(ways, around));
            let sum = lit.reduce(|a, b| std::array::from_fn(|k| a[k] + b[k]))?;
            Some(sum.map(|light| light / count))
        });
        // A height without a place has the light of the nearest that has one.
        let near = |height: usize| {
            let lit = (0..HEIGHTS).filter(|other| heights[*other].is_some());
            lit.min_by_key(|other| other.abs_diff(height))
                .and_then(|h| heights[h])
        };
        let first = near(0)?;
        let heights: [[Vec3; 3]; HEIGHTS] = std::array::from_fn(|h| near(h).unwrap_or(first));
        let bright = heights.map(|light| light[0].element_sum());
        let (most, all) = (
            bright.iter().copied().fold(0., f32::max),
            bright.iter().sum::<f32>(),
        );
        if most <= 0. {
            let levels = [1.; 12];
            return Some(Self {
                ways: first,
                levels,
            });
        }
        // Of the mean colour of all heights, as bright as the brightest.
        let way = |k: usize| heights.iter().map(|light| light[k]).sum::<Vec3>() * (most / all);
        let level = |i: usize| {
            let at = i as f32 / 11. * (HEIGHTS - 1) as f32;
            let low = (at as usize).min(HEIGHTS - 2);
            let (from, to) = (bright[low], bright[low + 1]);
            (from + (to - from) * (at - low as f32)) / most
        };
        Some(Self {
            ways: std::array::from_fn(way),
            levels: std::array::from_fn(level),
        })
    }
}

impl Place {
    /// `None` where no light can be told: in a wall.
    fn at(point: Vec3, around: Around<'_>) -> Option<Self> {
        let data = around.data;
        if AmbientVolume::around(around.volumes, point).is_some() {
            return Some(Self { point, map: None });
        }
        let open = data.leaf_at(point).is_some_and(|l| data.leaf_usable(l));
        let map = open.then(|| KeptLight::new(data, point));
        map.is_some().then_some(Self { point, map })
    }

    /// What comes to surfaces here that face these ways.
    fn light(&mut self, ways: [Vec3; 3], around: Around<'_>) -> [Vec3; 3] {
        if let Some(map) = &mut self.map {
            let light = map.now(around.data);
            return ways.map(|way| light.vertex_light(self.point, way, false));
        }
        let volume = AmbientVolume::around(around.volumes, self.point);
        let light = volume.and_then(|volume| volume.at(self.point, around.value));
        let light = super::LightState {
            ambient: light.map(|light| light.cube).unwrap_or_default(),
            ..Default::default()
        };
        ways.map(|way| light.ambient_light(way))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{point_light, split_world};
    use super::*;

    /// 4 thick, 48 wide from its hinge, 100 high.
    const DOOR: Sides = Sides {
        min: Vec3::new(-2., 0., -50.),
        max: Vec3::new(2., 48., 50.),
        first: None,
    };

    fn door(own: &ModelAmbient) -> (&ModelAmbient, &Sides) {
        (own, own.sides.as_ref().unwrap_or(&DOOR))
    }

    /// Open everywhere, with a lamp 40 before the closed door's front.
    fn lit(style: i32) -> LightingData {
        let mut data = split_world();
        data.leaves[1].contents = 0;
        let lamp = point_light(Vec3::new(42., 24., 0.), 1000.);
        data.lights = vec![super::super::WorldLight { style, ..lamp }];
        data
    }

    fn around<'a>(data: &'a LightingData, volumes: &'a [AmbientVolume]) -> Around<'a> {
        Around {
            data,
            volumes,
            value: &|_| 1.,
        }
    }

    fn cube(data: &LightingData, volumes: &[AmbientVolume], yaw: f32) -> [Vec3; 6] {
        let (pose, around) = (
            (Vec3::ZERO, Quat::from_rotation_z(yaw.to_radians())),
            around(data, volumes),
        );
        SideLight::new(around, door(&Default::default()), pose)
            .now(around, Vec3::ZERO)
            .0
    }

    #[test]
    fn a_side_gets_what_comes_to_it_and_nothing_of_what_comes_to_the_other() {
        let data = lit(0);
        let closed = cube(&data, &[], 0.);
        assert!(closed[0].x > 0.1, "{closed:?}");
        assert_eq!(closed[1], Vec3::ZERO);
        // The edge, of both.
        assert!((closed[2].x - closed[0].x / 2.).abs() < 1e-6);
        // Askew, a side still has none of the other's.
        let askew = cube(&data, &[], 45.);
        assert!(askew[0].x > 0. && askew[1] == Vec3::ZERO, "{askew:?}");
        assert_eq!((askew[0], askew[1]), (askew[2], askew[3]));
        // Turned round, the lamp is at its back.
        let round = cube(&data, &[], 180.);
        assert!(round[0].x > 0., "{round:?}");
    }

    #[test]
    fn a_side_goes_by_its_own_light_from_bottom_to_top() {
        let mut data = lit(0);
        // Under the front a lamp, and at the back one as high as the door's middle.
        data.lights[0].origin = Vec3::new(42., 24., -50.);
        data.lights
            .push(point_light(Vec3::new(-42., 24., 0.), 1000.));
        let around = around(&data, &[]);
        let own = ModelAmbient::default();
        let mut light = SideLight::new(around, door(&own), (Vec3::ZERO, Quat::IDENTITY));
        let (_, front) = light.now(around, Vec3::X * 90.);
        assert_eq!((front.base, front.step * 11.), (-46., 92.));
        assert!(front.levels.is_sorted_by(|a, b| a > b), "{front:?}");
        assert!(front.levels[0] == 1. && front.levels[11] < 0.3, "{front:?}");
        let (_, back) = light.now(around, Vec3::X * -90.);
        assert!((back.levels[0] - back.levels[11]).abs() < 1e-3, "{back:?}");
        assert!(back.levels[5] > back.levels[0], "{back:?}");
    }

    #[test]
    fn it_goes_dark_with_its_lamp() {
        let data = lit(33);
        let (own, pose) = (ModelAmbient::default(), (Vec3::ZERO, Quat::IDENTITY));
        let mut light = SideLight::new(around(&data, &[]), door(&own), pose);
        assert!(light.now(around(&data, &[]), Vec3::ZERO).0[0].x > 0.1);
        let mut values = [1.; 64];
        values[33] = 0.;
        data.styles.set(&values);
        assert_eq!(light.now(around(&data, &[]), Vec3::ZERO).0[0], Vec3::ZERO);
        assert!(!light.in_volume());
    }

    #[test]
    fn a_side_in_a_volume_has_the_light_of_its_samples() {
        let (data, sample) = (lit(0), |light: f32| ModelAmbient {
            cube: [Vec3::splat(light); 6],
            ..Default::default()
        });
        let room = AmbientVolume {
            min: Vec3::new(-100., -100., -100.),
            max: Vec3::new(0., 100., 100.),
            samples: vec![(Vec3::new(-50., 0., 0.), sample(3.))],
        };
        let light = cube(&data, std::slice::from_ref(&room), 0.);
        assert_eq!(light[1], Vec3::splat(3.));
        assert!(light[0].x > 0.1 && light[0].x < 3.);
        // The next room, which comes first and reaches past the wall, does not light it.
        let next = AmbientVolume {
            min: Vec3::new(-12., -100., -100.),
            max: Vec3::new(100., 100., 100.),
            samples: vec![(Vec3::new(50., 0., 0.), sample(9.))],
        };
        let max = Vec3::new(12., 100., 100.);
        let light = cube(
            &data,
            &[
                next,
                AmbientVolume {
                    max,
                    ..room.clone()
                },
            ],
            0.,
        );
        assert_eq!((light[0], light[1]), (Vec3::splat(9.), Vec3::splat(3.)));
        // A lamp of the room that an extension numbers past the map's styles.
        let mut room = room;
        room.samples[0].1.styles = vec![(70, [Vec3::ONE; 6])];
        let rooms = [room];
        let worth = |value| Around {
            value,
            ..around(&data, &rooms)
        };
        let pose = (Vec3::ZERO, Quat::IDENTITY);
        let mut light = SideLight::new(worth(&|_| 1.), door(&Default::default()), pose);
        assert!(light.in_volume());
        assert_eq!(light.now(worth(&|_| 1.), Vec3::ZERO).0[1], Vec3::splat(4.));
        assert_eq!(light.now(worth(&|_| 0.), Vec3::ZERO).0[1], Vec3::splat(3.));
    }

    #[test]
    fn its_own_light_goes_over_to_that_by_side_as_it_turns_away() {
        let data = lit(0);
        // The front in red and the back in green, with a lamp an extension numbers on both.
        let mut own = ModelAmbient {
            cube: [
                Vec3::X,
                Vec3::Y,
                Vec3::ZERO,
                Vec3::ZERO,
                Vec3::ZERO,
                Vec3::ZERO,
            ],
            styles: vec![(70, [Vec3::Z; 6])],
            ..Default::default()
        };
        let first = Some((Vec3::ZERO, Quat::IDENTITY));
        own.sides = Some(Sides { first, ..DOOR });
        let seen = |own: &ModelAmbient, yaw: f32, lamp: f32| {
            let pose = (Vec3::ZERO, Quat::from_rotation_z(yaw.to_radians()));
            let on = |_| lamp;
            let around = Around {
                value: &on,
                ..around(&data, &[])
            };
            let mut light = SideLight::new(around, door(own), pose);
            let _ = light.now(self::around(&data, &[]), Vec3::X * 90.);
            let (cube, profile) = light.now(around, Vec3::X * 90.);
            (cube[0], cube[1], profile.levels)
        };
        let (front, back, levels) = seen(&own, 0.1, 0.);
        assert!(front.distance(Vec3::X) < 0.01 && back.distance(Vec3::Y) < 0.01);
        assert!(levels.iter().all(|level| (level - 1.).abs() < 0.01));
        assert!(seen(&own, 0.1, 1.).0.distance(Vec3::new(1., 0., 1.)) < 0.01);
        let plain = ModelAmbient::default();
        let (own_30, by_side) = (seen(&own, 30., 0.), seen(&plain, 30., 0.));
        // The turned front and back are each of its own side only.
        assert!(own_30.1.distance(Vec3::Y * 0.5) < 1e-5, "{own_30:?}");
        assert!((own_30.0 - (Vec3::X + by_side.0) * 0.5).length() < 1e-5);
        assert_eq!(seen(&own, 61., 1.), seen(&plain, 61., 1.));
    }

    #[test]
    fn it_is_made_anew_on_the_way_and_where_the_model_stops() {
        let data = lit(0);
        let pose = |yaw: f32| (Vec3::ZERO, Quat::from_rotation_z(yaw.to_radians()));
        let light = SideLight::new(around(&data, &[]), door(&Default::default()), pose(0.));
        assert!(light.holds(pose(0.), true));
        assert!(light.holds(pose(5.), false));
        assert!(!light.holds(pose(5.), true));
        assert!(!light.holds(pose(9.), false));
    }
}
