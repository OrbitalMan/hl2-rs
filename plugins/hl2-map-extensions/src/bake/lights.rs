//! What shines: the lights the map's compiler recorded and the `light` entities an extension
//! adds, with the falloff the compiler gives them (Source SDK `utils/vrad/lightmap.cpp`).

use super::cull::{Extent, Shaft};
use super::packed::{Packed, fields};
use super::scene::FAR;
use crate::circuits;
use crate::geometry::Aabb;
use glam::Vec3;
use modkit_core::lighting::{EmitType, WorldLight};
use modkit_core::{Entity, World};

/// Light too faint to look for.
const FAINT: f32 = 1e-4;

#[derive(Clone, PartialEq)]
enum Shape {
    /// Parallel light from the sky, its rays spread by up to this much.
    Sun {
        spread: f32,
    },
    /// A lit face.
    Area,
    Point(Falloff),
    Spot {
        falloff: Falloff,
        inner: f32,
        outer: f32,
        exponent: f32,
    },
}

/// One over a quadratic of the distance, which stops growing at `cap`; with a `fade`, it goes
/// from all to nothing between two distances.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Falloff {
    /// Constant, linear and quadratic.
    terms: [f32; 3],
    cap: f32,
    fade: Option<(f32, f32)>,
}

impl Falloff {
    /// Half at `half`, 1/256 at `none`, as the compiler solves it.
    fn between(half: f32, none: f32) -> Self {
        let none = if none < half { 2. * half } else { none };
        let mut terms = [1., 0., 0.];
        // Where the curve would first grow brighter, the middle point moves to the straight line.
        for step in 0..=20 {
            let toward = step as f32 * 0.05;
            let line = 1. + 255. * half / none;
            let middle = 2. + (line - 2.) * toward;
            let quadratic = ((256. - 1.) / none - (middle - 1.) / half) / (none - half).max(1e-3);
            let linear = (middle - 1.) / half - quadratic * half;
            terms = [1., linear, quadratic];
            if 2. * quadratic + linear >= 0. {
                break;
            }
        }
        // Half stays at half, whatever the curve needed.
        let at_half = terms[0] + half * (terms[1] + half * terms[2]);
        let terms = terms.map(|t| t * 2. / at_half);
        let turns = -terms[1] / (2. * terms[2]);
        match terms[2] != 0. && turns > 0. {
            true => Self {
                terms,
                cap: turns,
                fade: Some((turns, 10. * turns)),
            },
            false => Self {
                terms,
                cap: f32::MAX,
                fade: None,
            },
        }
    }
    fn at(&self, distance: f32) -> f32 {
        let d = distance.max(1.).min(self.cap);
        let [constant, linear, quadratic] = self.terms;
        let light = 1. / (constant + d * (linear + d * quadratic));
        let Some((from, to)) = self.fade else {
            return light;
        };
        let t = 1. - ((distance - from) / (to - from)).clamp(0., 1.);
        light * t * t * t * (t * (t * 6. - 15.) + 10.)
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Light {
    shape: Shape,
    pub(super) origin: Vec3,
    /// The way it shines.
    normal: Vec3,
    pub(super) color: Vec3,
    /// Models get none of it farther away; 0: they always do. Faces are lit past it, as the map's
    /// compiler lights them (Source SDK `utils/vrad/lightmap.cpp`).
    radius: f32,
    /// An extension's: the map's own light has none of it.
    pub(super) added: bool,
    /// The style that scales it, of an extension's that can be switched; else 0.
    pub(super) style: u16,
}

fields!(Falloff { terms, cap, fade });
fields!(Light {
    shape,
    origin,
    normal,
    color,
    radius,
    added,
    style
});

impl Packed for Shape {
    fn pack(&self, to: &mut Vec<u8>) {
        match self {
            Self::Sun { spread } => (0u8, *spread).pack(to),
            Self::Area => 1u8.pack(to),
            Self::Point(falloff) => (2u8, *falloff).pack(to),
            Self::Spot {
                falloff,
                inner,
                outer,
                exponent,
            } => ((3u8, *falloff), [*inner, *outer, *exponent]).pack(to),
        }
    }
    fn unpack(from: &mut &[u8]) -> Option<Self> {
        Some(match u8::unpack(from)? {
            0 => Self::Sun {
                spread: f32::unpack(from)?,
            },
            1 => Self::Area,
            2 => Self::Point(Falloff::unpack(from)?),
            3 => {
                let falloff = Falloff::unpack(from)?;
                let [inner, outer, exponent] = Packed::unpack(from)?;
                Self::Spot {
                    falloff,
                    inner,
                    outer,
                    exponent,
                }
            }
            _ => return None,
        })
    }
}

/// Light arriving at a point: the way to its source and its strength square on.
pub(super) struct Ray {
    pub(super) toward: Vec3,
    pub(super) color: Vec3,
    /// Where it comes from; `None`: the sky.
    pub(super) source: Option<Vec3>,
}

impl Light {
    /// A light of the compiler's record; switchable ones are not part of the plain light.
    fn recorded(light: &WorldLight, spread: f32) -> Option<Self> {
        let falloff = Falloff {
            terms: light.attenuation,
            cap: f32::MAX,
            fade: None,
        };
        let shape = match light.kind {
            EmitType::Sky => Shape::Sun { spread },
            EmitType::Surface => Shape::Area,
            EmitType::Point => Shape::Point(falloff),
            EmitType::Spot => Shape::Spot {
                falloff,
                inner: light.stopdot,
                outer: light.stopdot2,
                exponent: light.exponent,
            },
            EmitType::Quake | EmitType::SkyAmbient => return None,
        };
        (light.style == 0).then_some(Self {
            shape,
            origin: light.origin,
            normal: light.normal,
            color: light.intensity,
            radius: light.radius,
            added: false,
            style: 0,
        })
    }

    /// A `light` entity with distances for half and for no light.
    fn of_entity(entity: &Entity) -> Option<Self> {
        let number = |key: &str| entity.get(key)?.trim().parse::<f32>().ok();
        if !circuits::is_light(entity) {
            return None;
        }
        let color = strength(entity.get("_light")?)?;
        let half = number("_fifty_percent_distance").filter(|&d| d > 0.)?;
        let none = number("_zero_percent_distance").unwrap_or(0.);
        let falloff = Falloff::between(half, none);
        let (shape, normal) = match entity.class() {
            "light_spot" => cone(entity, falloff),
            _ => (Shape::Point(falloff), Vec3::NEG_Z),
        };
        Some(Self {
            shape,
            origin: entity.origin(),
            normal,
            color,
            radius: 0.,
            added: true,
            style: circuits::style(entity).unwrap_or(0),
        })
    }

    pub(super) fn is_sun(&self) -> bool {
        matches!(self.shape, Shape::Sun { .. })
    }

    /// Converts an added point or spot light into a `WorldLight` for dynamic model lighting.
    fn to_world_light(&self) -> Option<WorldLight> {
        let safe_terms = |falloff: &Falloff| {
            if falloff.terms[2] < 0. || falloff.fade.is_some() {
                // `source.wesl` has no cap/fade; clamp to a monotonic non-negative falloff.
                [falloff.terms[0].max(1e-3), falloff.terms[1].max(0.), 0.]
            } else {
                falloff.terms
            }
        };
        let (kind, attenuation, stopdot, stopdot2, exponent) = match &self.shape {
            Shape::Point(falloff) => (EmitType::Point, safe_terms(falloff), 0., 0., 0.),
            Shape::Spot {
                falloff,
                inner,
                outer,
                exponent,
            } => {
                let (inner, exponent) = with_cosine((*inner, *outer), *exponent);
                (EmitType::Spot, safe_terms(falloff), inner, *outer, exponent)
            }
            Shape::Sun { .. } | Shape::Area => return None,
        };
        Some(WorldLight {
            origin: self.origin,
            intensity: self.color,
            normal: self.normal,
            kind,
            style: i32::from(self.style),
            stopdot,
            stopdot2,
            exponent,
            radius: self.radius,
            attenuation,
            flags: 0,
        })
    }

    /// No point of a box gets more than this, whichever way it is turned.
    pub(super) fn most(&self, bounds: Aabb) -> f32 {
        let near = self.origin.clamp(bounds.min, bounds.max);
        let distance = near.distance(self.origin);
        let strength = match &self.shape {
            Shape::Sun { .. } => 1.,
            Shape::Area => 1. / (distance * distance).max(1.),
            Shape::Point(falloff) | Shape::Spot { falloff, .. } => falloff.at(distance),
        };
        self.color.max_element() * strength
    }

    /// Whether a model there is near enough for it.
    pub(super) fn lights_model(&self, p: Vec3) -> bool {
        self.radius <= 0. || self.origin.distance(p) <= self.radius
    }

    /// Whether any point there may get light of it with nothing in the way.
    pub(super) fn comes_to(&self, bounds: Aabb) -> bool {
        self.is_sun() || self.most(bounds) > FAINT
    }

    /// Whether any point of a face may get light of it with nothing in the way.
    pub(super) fn may_reach(&self, place: &Extent) -> bool {
        if self.is_sun() {
            return true;
        }
        let bounds = place.bounds;
        // A lit face and a spot of up to half a turn shine only forward.
        let forward = match self.shape {
            Shape::Area => true,
            Shape::Spot { outer, .. } => outer >= 0.,
            _ => false,
        };
        let front = || {
            let ahead = self.normal.cmpgt(Vec3::ZERO);
            let corner = Vec3::select(ahead, bounds.max, bounds.min);
            (corner - self.origin).dot(self.normal) > 0.
        };
        let before = |(p, normal): (Vec3, Vec3)| (self.origin - p).dot(normal) > 0.;
        place.plane.is_none_or(before) && (!forward || front()) && self.most(bounds) > FAINT
    }

    /// All ways its light may take to a face.
    pub(super) fn shaft(&self, place: &Extent) -> Shaft {
        match self.shape {
            // Made whole again, a way that is off by the spread may be off by a little more.
            Shape::Sun { spread } => {
                Shaft::along(place.bounds, -self.normal, (spread * 2. + 1e-3, FAR))
            }
            _ => Shaft::to_point(place.bounds, self.origin),
        }
    }

    /// The light at `p`, if any would arrive there with nothing in the way. `part` (0 to 1 each)
    /// picks a point of a sun that has a size.
    pub(super) fn arrive(&self, p: Vec3, part: (f32, f32)) -> Option<Ray> {
        if let Shape::Sun { spread } = self.shape {
            let (a, b) = self.normal.any_orthonormal_pair();
            let (sin, cos) = (part.1 * std::f32::consts::TAU).sin_cos();
            let off = (a * cos + b * sin) * spread * part.0.sqrt();
            return Some(Ray {
                toward: (off - self.normal).normalize(),
                color: self.color,
                source: None,
            });
        }
        let way = self.origin - p;
        let distance = way.length();
        let toward = way / distance.max(1e-3);
        let facing = -toward.dot(self.normal);
        let strength = match &self.shape {
            Shape::Sun { .. } => return None,
            Shape::Area => facing / (distance * distance).max(1.),
            Shape::Point(falloff) => falloff.at(distance),
            Shape::Spot {
                falloff,
                inner,
                outer,
                exponent,
            } => {
                if facing <= *outer {
                    return None;
                }
                falloff.at(distance) * angular(facing, (*inner, *outer), *exponent)
            }
        };
        let color = self.color * strength;
        (color.max_element() > FAINT).then_some(Ray {
            toward,
            color,
            source: Some(self.origin),
        })
    }
}

/// What a `_light` comes to: a colour and how strong it is.
pub(crate) fn strength(light: &str) -> Option<Vec3> {
    let mut light = light.split_whitespace().map(str::parse::<f32>);
    let mut next = || light.next()?.ok();
    let (color, strength) = ([next()?, next()?, next()?], next()?);
    Some(Vec3::from(color.map(|c| (c / 255.).powf(2.2))) * strength / 255.)
}

/// What a spot gives off its middle, by the cosine of the way: its edge, and up to half a turn
/// wide the cosine itself.
fn angular(facing: f32, (inner, outer): (f32, f32), exponent: f32) -> f32 {
    let edge = ((facing - outer) / (inner - outer).max(1e-6)).clamp(0., 1.);
    let edge = match exponent {
        0. | 1. => edge,
        e => edge.powf(e),
    };
    // Standard spotlights (_cone <= 90°, outer >= 0) apply Lambert cosine (`facing`);
    // wide-angle lanterns (_cone > 90°, outer < 0) emit omnidirectionally within their cone.
    if outer < 0. { edge } else { facing * edge }
}

/// The inner cosine and the exponent by which a spot without that cosine, as models are lit, comes
/// nearest to one with it.
fn with_cosine((inner, outer): (f32, f32), exponent: f32) -> (f32, f32) {
    const STEPS: usize = 32;
    if outer < 0. {
        return (inner, exponent);
    }
    let part = |n: usize| (n as f32 + 0.5) / STEPS as f32;
    let off = |&(own, e): &(f32, f32)| {
        let ways = (0..STEPS).map(|n| outer + (1. - outer) * part(n));
        let off = ways.map(|facing| {
            let edge = ((facing - outer) / (own - outer)).clamp(0., 1.).powf(e);
            (edge - angular(facing, (inner, outer), exponent)).powi(2)
        });
        off.sum::<f32>()
    };
    // Past 1 it never comes to all of it.
    let wider = (0..=STEPS).map(|n| inner + (1.3 - inner) * n as f32 / STEPS as f32);
    let all = wider.filter(|own| own - outer > 1e-3).flat_map(|own| {
        let steeper = (0..=STEPS).map(move |n| exponent.max(0.5) + n as f32 * 0.125);
        steeper.map(move |e| (own, e))
    });
    all.min_by(|a, b| off(a).total_cmp(&off(b)))
        .unwrap_or((inner, exponent))
}

/// The shape and way of a `light_spot`: its pitch, yaw and roll, and the degrees from the
/// middle where it starts to fade and ends.
fn cone(entity: &Entity, falloff: Falloff) -> (Shape, Vec3) {
    let number = |key: &str| entity.get(key).and_then(|v| v.trim().parse::<f32>().ok());
    let cos = |key: &str, own: f32| number(key).unwrap_or(own).to_radians().cos();
    let angles = entity.get("angles").and_then(modkit_core::parse_vec3);
    let angles = angles.unwrap_or(Vec3::new(90., 0., 0.));
    let (pitch, yaw) = (angles.x.to_radians(), angles.y.to_radians());
    let way = Vec3::new(
        pitch.cos() * yaw.cos(),
        pitch.cos() * yaw.sin(),
        -pitch.sin(),
    );
    let shape = Shape::Spot {
        falloff,
        inner: cos("_inner_cone", 30.),
        outer: cos("_cone", 45.),
        exponent: number("_exponent").unwrap_or(1.),
    };
    (shape, way)
}

/// The lights of the map, of the files before and of the entities from `added` on, and the light
/// of the open sky.
pub(super) fn all(world: &World, added: usize) -> (Vec<Light>, Vec3) {
    let sun = world
        .entities
        .iter()
        .find(|e| e.class() == "light_environment");
    let spread = sun.and_then(|e| e.get("SunSpreadAngle")?.trim().parse::<f32>().ok());
    let spread = spread.unwrap_or(0.).to_radians().sin();
    let recorded = world.lighting.as_deref().map_or(&[][..], |l| &l.lights);
    let sky = recorded.iter().filter(|l| l.kind == EmitType::SkyAmbient);
    let sky = sky.map(|l| l.intensity).sum();
    let lights = recorded.iter().filter_map(|l| Light::recorded(l, spread));
    // Those the compiler knew are in its record, or are switched and not part of the plain light.
    let known = |e: &Entity| {
        let style = e.get("style").is_some_and(|s| s.trim() != "0");
        style
            || recorded
                .iter()
                .any(|l| l.origin.distance_squared(e.origin()) < 1.)
    };
    let entities = world.entities.iter().enumerate();
    let entities = entities.filter(|(i, e)| *i >= added || circuits::is_light(e) && !known(e));
    // What was there is dimmed as the record is.
    let dimmed = world.light_tint.map_or(Vec3::ONE, Vec3::from_array);
    let entities = entities.filter_map(|(i, e)| {
        let light = Light::of_entity(e)?;
        let added = i >= added;
        let scale = if added { Vec3::ONE } else { dimmed };
        Some(Light {
            added,
            color: light.color * scale,
            ..light
        })
    });
    (
        lights.chain(entities.filter(|l| l.style == 0)).collect(),
        sky,
    )
}

/// The lights that extensions' styles switch, by style: those there before `added` too.
pub(super) fn switched(world: &World, added: usize) -> Vec<Light> {
    let entities = world.entities.iter().enumerate();
    let own = entities.filter(|(_, e)| circuits::style(e).is_some());
    let lights = own.filter_map(|(i, e)| {
        Some(Light {
            added: i >= added,
            ..Light::of_entity(e)?
        })
    });
    let mut lights: Vec<_> = lights.collect();
    lights.sort_by_key(|l| l.style);
    lights
}

/// Appends always-on `light` and `light_spot` entities added from `added` on to
/// `world.lighting.lights` so stock dynamic props, doors, NPCs, and viewmodels receive direct
/// light from map-extension and style lights. Switchable circuit/lamp lights are skipped because
/// `LightingData::state_at` treats all world lights as always on.
pub(super) fn publish(world: &mut World, added: usize) {
    let extra: Vec<WorldLight> = world.entities[added..]
        .iter()
        .filter(|e| {
            circuits::is_light(e)
                && e.get(circuits::KEY).is_none()
                && e.get(circuits::LAMP).is_none()
                && e.get("spawnflags")
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .is_none_or(|f| f & 1 == 0)
                && e.get("pattern").is_none_or(|p| p.trim() != "a")
        })
        .filter_map(|e| Light::of_entity(e)?.to_world_light())
        .collect();
    if extra.is_empty() {
        return;
    }
    let Some(lighting) = &mut world.lighting else {
        return;
    };
    let lighting = std::sync::Arc::make_mut(lighting);
    lighting.lights.extend(extra);
    lighting.build_index();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lamp_is_half_as_bright_at_one_distance_and_almost_out_at_the_other() {
        for (half, none) in [(96., 280.), (160., 420.), (100., 4000.)] {
            let falloff = Falloff::between(half, none);
            assert!(
                (falloff.at(half) - 0.5).abs() < 0.01,
                "{half} {none}: {falloff:?}"
            );
            assert!(
                falloff.at(none) < 0.1,
                "{half} {none}: {}",
                falloff.at(none)
            );
            let steps = (1..200).map(|d| falloff.at(d as f32 * none / 100.));
            assert!(steps.is_sorted_by(|a, b| a >= b), "{half} {none}");
        }
    }

    #[test]
    fn wide_spot_lights_above_horizontal_and_spares_the_ceiling() {
        let spot = |inner: f32, outer: f32| Light {
            origin: Vec3::ZERO,
            normal: -Vec3::Z,
            color: Vec3::splat(1000.),
            radius: 0.,
            shape: Shape::Spot {
                falloff: Falloff::between(100., 400.),
                inner: inner.to_radians().cos(),
                outer: outer.to_radians().cos(),
                exponent: 1.,
            },
            added: true,
            style: 0,
        };
        let at_angle = |deg: f32| {
            let r = deg.to_radians();
            Vec3::new(r.sin(), 0., -r.cos()) * 50.
        };
        let lantern = spot(115., 145.);
        let down = lantern
            .arrive(at_angle(0.), (0., 0.))
            .expect("downward lit");
        let side = lantern
            .arrive(at_angle(90.), (0., 0.))
            .expect("horizontal lit");
        let upper = lantern
            .arrive(at_angle(120.), (0., 0.))
            .expect("120 deg lit");
        assert!((side.color.x - down.color.x).abs() < 1e-3);
        assert!(upper.color.x > 0. && upper.color.x < down.color.x);
        assert!(lantern.arrive(at_angle(160.), (0., 0.)).is_none());

        let narrow = spot(50., 70.);
        let narrow_down = narrow.arrive(at_angle(0.), (0., 0.)).expect("narrow down");
        let narrow_45 = narrow.arrive(at_angle(45.), (0., 0.)).expect("narrow 45");
        assert!(narrow_45.color.x < narrow_down.color.x * 0.8);
    }

    #[test]
    fn a_spot_reaches_a_face_it_lights_beside_its_nearest_point() {
        let mut spot = Light {
            origin: Vec3::new(0., 0., 64.),
            normal: Vec3::new(1., 0., -0.2).normalize(),
            color: Vec3::splat(1000.),
            radius: 0.,
            shape: Shape::Spot {
                falloff: Falloff::between(100., 400.),
                inner: 10f32.to_radians().cos(),
                outer: 20f32.to_radians().cos(),
                exponent: 1.,
            },
            added: true,
            style: 0,
        };
        let floor = |from: f32, to: f32| {
            let (min, max) = (Vec3::new(from, -32., 0.), Vec3::new(to, 32., 0.));
            Extent::new(Aabb { min, max }, Some((Vec3::ZERO, Vec3::Z)))
        };
        assert!(spot.arrive(Vec3::ZERO, (0., 0.)).is_none(), "not under it");
        assert!(spot.arrive(Vec3::new(320., 0., 0.), (0., 0.)).is_some());
        assert!(spot.may_reach(&floor(0., 400.)));
        assert!(!spot.may_reach(&floor(-400., -100.)), "behind it");
        spot.origin.z = -8.;
        assert!(!spot.may_reach(&floor(0., 400.)), "under the floor");
    }

    #[test]
    fn a_spot_without_the_cosine_comes_near_one_with_it() {
        for (inner, outer, exponent) in [
            (10., 55., 2.),
            (22., 68., 1.5),
            (18., 45., 1.5),
            (35., 80., 1.),
        ] {
            let cone = [inner, outer].map(|d: f32| d.to_radians().cos());
            let (own, e) = with_cosine((cone[0], cone[1]), exponent);
            for deg in 0..90 {
                let facing = (deg as f32).to_radians().cos();
                let edge = ((facing - cone[1]) / (own - cone[1])).clamp(0., 1.).powf(e);
                let off = edge - angular(facing, (cone[0], cone[1]), exponent);
                assert!(off.abs() < 0.075, "{inner} {outer} at {deg}: {off}");
            }
        }
        assert_eq!(
            with_cosine((-0.4, -0.8), 1.2),
            (-0.4, 1.2),
            "a lantern has none"
        );
    }

    #[test]
    fn publish_adds_always_on_lights_to_world_lighting_and_skips_circuits() {
        let mut world = World {
            lighting: Some(std::sync::Arc::new(
                modkit_core::lighting::LightingData::default(),
            )),
            ..Default::default()
        };
        let make = |props: &[(&str, &str)]| Entity {
            properties: props
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        };
        world.entities.push(make(&[
            ("classname", "light_spot"),
            ("origin", "10 20 30"),
            ("angles", "90 0 0"),
            ("targetname", "night_stock_lights"),
            ("pattern", "m"),
            ("_light", "255 210 140 1200"),
            ("_inner_cone", "115"),
            ("_cone", "145"),
            ("_fifty_percent_distance", "300"),
            ("_zero_percent_distance", "700"),
        ]));
        world.entities.push(make(&[
            ("classname", "light"),
            ("origin", "40 50 60"),
            ("_circuit", "hall"),
            ("_light", "255 255 255 200"),
            ("_fifty_percent_distance", "100"),
        ]));
        publish(&mut world, 0);
        let lighting = world.lighting.as_ref().unwrap();
        assert_eq!(lighting.lights.len(), 1);
        assert_eq!(lighting.lights[0].kind, EmitType::Spot);
        assert_eq!(lighting.lights[0].origin, Vec3::new(10., 20., 30.));
        assert!(lighting.lights[0].stopdot2 < 0.);
        assert!(lighting.index.is_some());
    }

    /// A lamp that no record has, such as one whose compiled light was taken out.
    #[test]
    fn a_lamp_from_before_a_style_is_dimmed_as_the_record_is() {
        let lamp = || Entity {
            properties: [
                ("classname", "light"),
                ("_light", "255 255 255 200"),
                ("_fifty_percent_distance", "100"),
            ]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into(),
        };
        let world = World {
            entities: vec![lamp(), lamp()],
            light_tint: Some([0.1, 0.2, 0.3]),
            ..Default::default()
        };
        let (lights, _) = all(&world, 1);
        let [old, new] = [0, 1].map(|i| lights[i].color);
        assert!(
            old.abs_diff_eq(new * Vec3::new(0.1, 0.2, 0.3), 1e-5),
            "{old} {new}"
        );
    }
}
