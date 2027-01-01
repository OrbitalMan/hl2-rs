//! Shadows of thin fixed models, such as a ladder's rungs, on the lit faces behind them. The bake
//! takes no model for a wall, and a rung is thinner than a texel of a wall. So once the light of all
//! files lies, the part of each face that such a shadow falls on gets finer texels: the light it has,
//! less what the model keeps out of each lamp's.

use super::super::crew::Crew;
use super::super::lights::{self, Light};
use super::super::page::{self, Slot, Texel, tangents};
use super::super::props::{self, Props};
use super::super::scene::{Scene, Shape};
use super::super::tree::Tree;
use super::super::{layers, open, shine};
use super::{Face, Hills, faces_of, take_out_of};
use crate::geometry::{Aabb, Rect, triangle_in_rect, triangle_minus_rect};
use glam::{Mat2, Vec2, Vec3};
use modkit_core::studio_decals::ray_triangle;
use modkit_core::world_extension::ModelShapes;
use modkit_core::{Entity, Surface, World, parse_vec3};
use std::sync::Arc;

/// The key of a model of a map file that throws shadows: the units a texel of them covers.
const KEY: &str = "_lightingshadow";
/// How far behind a model its shadow is followed. Lamps have a size, so that of a thin thing is
/// gone by then; from half of it on it fades.
const BEHIND: f32 = 48.;
/// The most texels a shadow's place has a side.
const MOST: usize = 256;
/// What a shadow leaves of a lamp's light at least.
const LEAST: f32 = 0.1;
/// Rays across a texel.
const ACROSS: usize = 3;

/// A model that throws shadows, as it stands.
struct Thrower {
    triangles: Vec<[Vec3; 3]>,
    boxes: Vec<Aabb>,
    tree: Tree,
    bounds: Aabb,
    luxel: f32,
}

impl Thrower {
    fn of(entity: &Entity, models: &dyn ModelShapes) -> Option<Self> {
        let luxel = entity.get(KEY)?.trim().parse::<f32>().ok()?;
        let luxel = Some(luxel).filter(|units| (0.25..=16.).contains(units))?;
        let angles = entity.get("angles").and_then(parse_vec3);
        let turn = props::turn(angles.unwrap_or_default());
        let scale = crate::placed::model_scale(entity);
        let at = |p: Vec3| turn * (p * scale) + entity.origin();
        let triangles = models.triangles(entity.get("model")?);
        let triangles: Vec<_> = triangles.into_iter().map(|t| t.map(at)).collect();
        let around = |[a, b, c]: &[Vec3; 3]| Aabb {
            min: a.min(*b).min(*c),
            max: a.max(*b).max(*c),
        };
        let boxes: Vec<Aabb> = triangles.iter().map(around).collect();
        Some(Self {
            bounds: boxes.iter().copied().reduce(Aabb::union)?,
            tree: Tree::new(&boxes),
            triangles,
            boxes,
            luxel,
        })
    }

    /// How much of a lamp's light it keeps from a point: 0 to 1.
    fn keeps_out(&self, lamp: &Light, p: Vec3) -> f32 {
        let way = lamp.origin - p;
        let far = way.length().min(BEHIND);
        let along = way.normalize_or_zero();
        let mut nearest = BEHIND;
        self.tree.ray((p, along), far, |i, limit| {
            let enters = self.boxes[i].expanded(0.01).ray_entry(p, along, limit);
            let hit = enters.and_then(|_| ray_triangle(self.triangles[i], p, along, limit));
            hit.map_or(limit, |(t, ..)| {
                nearest = t;
                t
            })
        });
        ((BEHIND - nearest) / (BEHIND / 2.)).min(1.)
    }

    /// Where on a flat face its shadow from a lamp may lie, by the face's tangents.
    fn shadow(&self, lamp: &Light, face: &Face) -> Option<Rect> {
        let (on, normal) = (face.corners[0][0], face.normals[0]);
        let above = |p: Vec3| normal.dot(p - on);
        let high = above(lamp.origin);
        // Farther off, or past the lamp, nothing of it falls on the face.
        let top = BEHIND.min(high - 1.);
        if top <= 0. {
            return None;
        }
        let axes = tangents(normal);
        let flat = |p: Vec3| Vec2::new(p[axes.0], p[axes.1]);
        let mut place = Rect {
            min: Vec2::MAX,
            max: Vec2::MIN,
        };
        for [a, b, c] in &self.triangles {
            for (a, b) in [(*a, *b), (*b, *c), (*c, *a)] {
                let (from, to) = (above(a), above(b));
                if from.max(to) <= 0. || from.min(to) >= top {
                    continue;
                }
                for end in [from, to] {
                    let p = match from == to {
                        true => a,
                        false => a.lerp(b, (end.clamp(0., top) - from) / (to - from)),
                    };
                    let on = lamp.origin + (p - lamp.origin) * (high / (high - above(p)));
                    place.min = place.min.min(flat(on));
                    place.max = place.max.max(flat(on));
                }
            }
        }
        let room = self.bounds.expanded(BEHIND);
        let edge = Vec2::splat(self.luxel * 2.);
        let (low, high) = (room.min.max(face.bounds.min), room.max.min(face.bounds.max));
        let place = Rect {
            min: (place.min - edge).max(flat(low)),
            max: (place.max + edge).min(flat(high)),
        };
        ((place.max - place.min).min_element() >= self.luxel * 2.).then_some(place)
    }
}

/// The straight light of a lamp on the texels of a face that count.
struct Straight<'a> {
    lamp: &'a Light,
    light: Vec<Vec3>,
}

/// A face that a shadow falls on, and where.
struct Fallen<'a> {
    face: Face,
    place: Rect,
    lamps: Vec<Straight<'a>>,
}

/// The part of a face with a shadow, as a face of its own.
struct Strip {
    slot: Slot,
    surface: Surface,
    light: Vec<Texel>,
    layers: Vec<layers::Layer>,
}

impl Face {
    fn is_flat(&self) -> bool {
        let (on, normal) = (self.corners[0][0], self.normals[0]);
        let mut corners = self.corners.iter().flatten();
        corners.all(|p| normal.dot(*p - on).abs() < 0.1)
    }

    /// Where a point of a flat face lies among its own texels.
    fn spot_of(&self, p: Vec3) -> Vec2 {
        let (origin, across, down) = self.plane;
        let along = Mat2::from_cols(
            Vec2::new(across.length_squared(), across.dot(down)),
            Vec2::new(across.dot(down), down.length_squared()),
        );
        let p = p - origin;
        let spot = along.inverse() * Vec2::new(p.dot(across), p.dot(down));
        spot - Vec2::new(self.from.0 as f32, self.from.1 as f32)
    }

    /// The texels that the light at a spot is drawn from, with how much each counts.
    fn drawn(&self, spot: Vec2) -> [(usize, f32); 4] {
        let last = Vec2::new(self.texels.0 as f32, self.texels.1 as f32) - 1.;
        let spot = spot.clamp(Vec2::ZERO, last);
        let (low, part) = (spot.floor(), spot.fract());
        let high = (low + 1.).min(last);
        let number = |x: f32, y: f32| y as usize * self.texels.0 + x as usize;
        [
            (number(low.x, low.y), (1. - part.x) * (1. - part.y)),
            (number(high.x, low.y), part.x * (1. - part.y)),
            (number(low.x, high.y), (1. - part.x) * part.y),
            (number(high.x, high.y), part.x * part.y),
        ]
    }

    /// The straight light of a lamp on the texels that the light in `place` is drawn from.
    fn straight<'a>(
        &self,
        (lamp, place): (&'a Light, Rect),
        (scene, crew): (&Scene, &Crew),
    ) -> Option<Straight<'a>> {
        let (on, normal) = (self.corners[0][0], self.normals[0]);
        let axes = tangents(normal);
        let corner = |x: f32, y: f32| {
            let mut p = on;
            (p[axes.0], p[axes.1]) = (x, y);
            let axis = 3 - axes.0 - axes.1;
            p[axis] -= normal.dot(p - on) / normal[axis];
            self.spot_of(p)
        };
        let corners = [
            corner(place.min.x, place.min.y),
            corner(place.max.x, place.min.y),
            corner(place.min.x, place.max.y),
            corner(place.max.x, place.max.y),
        ];
        let low = corners.into_iter().fold(Vec2::MAX, Vec2::min).floor();
        let high = corners.into_iter().fold(Vec2::MIN, Vec2::max).ceil();
        let counts = |n: &usize| {
            let at = Vec2::new((n % self.texels.0) as f32, (n / self.texels.0) as f32);
            at.cmpge(low).all() && at.cmple(high).all()
        };
        let numbers: Vec<usize> = (0..self.texels.0 * self.texels.1).filter(counts).collect();
        let lit = crew.each(&numbers, |&n| {
            let points = open(scene, |by| self.point(n, by));
            shine(lamp, scene, &points, &self.normals).0[0]
        });
        let mut light = vec![Vec3::ZERO; self.texels.0 * self.texels.1];
        numbers.iter().zip(lit).for_each(|(n, lit)| light[*n] = lit);
        let shows = light.iter().any(|l| l.max_element() > layers::SHOWS);
        shows.then_some(Straight { lamp, light })
    }
}

/// Light less what is kept out of it, by the share of the plain light that is.
fn less(light: Texel, out: Vec3) -> Texel {
    let left = |whole: f32, out: f32| match whole > 1e-6 {
        true => (1. - out / whole).clamp(LEAST, 1.),
        false => 1.,
    };
    let [x, y, z] = [0, 1, 2].map(|c| left(light[0][c], out[c]));
    light.map(|light| light * Vec3::new(x, y, z))
}

impl Fallen<'_> {
    fn of<'a>(
        face: Face,
        (thrower, lamps): (&Thrower, &'a [Light]),
        by: (&Scene, &Crew),
    ) -> Option<Fallen<'a>> {
        let extent = face.extent();
        let near = lamps.iter().filter(|lamp| lamp.may_reach(&extent));
        let near = near.filter_map(|lamp| {
            let place = thrower.shadow(lamp, &face)?;
            Some((face.straight((lamp, place), by)?, place))
        });
        let (lamps, places): (Vec<_>, Vec<_>) = near.unzip();
        let place = places.into_iter().reduce(|a, b| Rect {
            min: a.min.min(b.min),
            max: a.max.max(b.max),
        })?;
        // For the light of both in all of it.
        let lamps = lamps.into_iter();
        let lamps = lamps.filter_map(|straight| face.straight((straight.lamp, place), by));
        Some(Fallen {
            lamps: lamps.collect(),
            face,
            place,
        })
    }

    /// The part of the face with the shadow, lit anew; `None` where none shows.
    fn strip(&self, world: &World, thrower: &Thrower, crew: &Crew) -> Option<Strip> {
        let face = &self.face;
        let axes = tangents(face.normals[0]);
        let inside = face.cut(world, |t| triangle_in_rect(t, axes, self.place));
        let surface = Surface {
            background: false,
            material: world.surfaces[face.surface].material.clone(),
            indices: (0..inside.len() as u32 * 3).collect(),
            vertices: inside.into_iter().flatten().collect(),
            lightmap: None,
            flex_source: None,
        };
        let slot = Slot::new((0, &surface), 0, (thrower.luxel, MOST))?;
        let texels: Vec<usize> = (0..slot.texels()).collect();
        let lit = crew.each(&texels, |n| {
            let at = (n % slot.luxels.0, n / slot.luxels.0);
            let drawn = face.drawn(face.spot_of(slot.point(at, Vec2::ZERO)));
            let out = self.lamps.iter().map(|Straight { lamp, light }| {
                let straight: Vec3 = drawn.iter().map(|(n, part)| light[*n] * *part).sum();
                if straight.max_element() <= 0. {
                    return (lamp.style, Vec3::ZERO);
                }
                let part = |n: usize| (n as f32 + 0.5) / ACROSS as f32 - 0.5;
                let points = (0..ACROSS * ACROSS)
                    .map(|n| slot.point(at, Vec2::new(part(n % ACROSS), part(n / ACROSS))));
                let kept: f32 = points.map(|p| thrower.keeps_out(lamp, p)).sum();
                (lamp.style, straight * kept / (ACROSS * ACROSS) as f32)
            });
            let out: Vec<(u16, Vec3)> = out.collect();
            let of = |style: u16, light: &dyn Fn(usize) -> Texel| {
                let mut sum = Texel::default();
                for (n, part) in drawn {
                    let texel = light(n);
                    sum.iter_mut().zip(texel).for_each(|(s, l)| *s += l * part);
                }
                let out = out.iter().filter(|(of, _)| *of == style);
                match out.map(|(_, light)| *light).sum::<Vec3>() {
                    Vec3::ZERO => sum,
                    out => less(sum, out),
                }
            };
            let layers = face.layers.iter();
            let layers = layers.map(|layer| of(layer.style, &|n| layer.light[n]));
            let shows = out.iter().any(|(_, l)| l.max_element() > layers::SHOWS);
            (
                of(0, &|n| face.light(world, n)),
                layers.collect::<Vec<_>>(),
                shows,
            )
        });
        if !lit.iter().any(|(.., shows)| *shows) {
            return None;
        }
        let light: Vec<Texel> = lit.iter().map(|(light, ..)| *light).collect();
        let layer = |(i, layer): (usize, &layers::Layer)| layers::Layer {
            style: layer.style,
            light: lit.iter().map(|(_, layers, _)| layers[i]).collect(),
        };
        let mut layers = face.layers.iter().enumerate().map(layer).collect();
        layers::begin_with(&mut layers, &light);
        Some(Strip {
            slot,
            surface,
            light,
            layers,
        })
    }
}

/// What map files added to a world.
pub(crate) struct Added {
    /// Their first entity.
    first: usize,
    /// Before which entity the steady lamps were dimmed since with all the light there was, and by how much.
    pub(crate) dimmed: (usize, Vec3),
}

impl Added {
    /// What is added from now on.
    pub(crate) fn to(world: &World) -> Self {
        Self {
            first: world.entities.len(),
            dimmed: (0, Vec3::ONE),
        }
    }

    /// Its lamps, as bright as their light lies in the world. The record has others, and some of these once more.
    fn lamps(&self, world: &World) -> Vec<Light> {
        let steady = |from: usize| {
            let lamps = lights::all(world, from).0.into_iter();
            lamps.filter(|lamp| lamp.added).collect::<Vec<_>>()
        };
        let (until, scale) = self.dimmed;
        let mut lamps = steady(self.first);
        let old = lamps.len() - steady(until.max(self.first)).len();
        lamps[..old].iter_mut().for_each(|lamp| lamp.color *= scale);
        let switched = lights::switched(world, self.first).into_iter();
        lamps.extend(switched.filter(|lamp| lamp.added));
        lamps
    }
}

/// Lays the shadows of the added models that ask for them on the faces of a world whose light is finished.
pub(in crate::bake) fn shade(
    world: &mut World,
    models: &dyn ModelShapes,
    (added, crew): (&Added, &Crew),
) {
    let marked = world.entities.iter().skip(added.first);
    let throwers: Vec<Thrower> = marked.filter_map(|e| Thrower::of(e, models)).collect();
    if throwers.is_empty() {
        return;
    }
    let lamps = added.lamps(world);
    let props = Props::new(world, models);
    for thrower in &throwers {
        let strips = {
            let solids = Shape {
                surfaces: &[],
                ..Shape::of(world)
            };
            let scene = Scene::new(world, (&solids, &props), &[]);
            let room = thrower.bounds.expanded(BEHIND);
            let faces = faces_of(world, &Hills::new(), |_, surface| {
                !surface.background && comes_to(surface, room)
            });
            let faces = faces.into_iter();
            let faces = faces.filter(|f| f.bounds.touches(room) && f.is_flat());
            let fallen =
                faces.filter_map(|face| Fallen::of(face, (thrower, &lamps), (&scene, crew)));
            let strips = fallen.filter_map(|fallen| {
                let strip = fallen.strip(world, thrower, crew)?;
                Some((fallen.face, fallen.place, strip))
            });
            strips.collect::<Vec<_>>()
        };
        lay(world, strips);
    }
}

/// Whether a triangle of it may reach into a space.
fn comes_to(surface: &Surface, room: Aabb) -> bool {
    let at = |i: u32| surface.vertices[i as usize].position;
    surface.indices.as_chunks::<3>().0.iter().any(|t| {
        let [a, b, c] = t.map(at);
        let (min, max) = (a.min(b).min(c), a.max(b).max(c));
        Aabb { min, max }.touches(room)
    })
}

/// Cuts the strips out of their faces and gives them a page.
fn lay(world: &mut World, strips: Vec<(Face, Rect, Strip)>) {
    if strips.is_empty() {
        return;
    }
    let rest: Vec<_> = strips
        .iter()
        .map(|(face, place, _)| {
            let axes = tangents(face.normals[0]);
            let rest = face.cut(world, |t| triangle_minus_rect(t, axes, *place));
            (face.surface, rest)
        })
        .collect();
    let gone = strips
        .iter()
        .map(|(face, ..)| (face.surface, &face.triangles));
    take_out_of(gone, &mut world.surfaces);
    for (surface, rest) in rest {
        let surface = &mut world.surfaces[surface];
        let first = surface.vertices.len() as u32;
        surface.vertices.extend(rest.into_iter().flatten());
        surface.indices.extend(first..surface.vertices.len() as u32);
    }
    let (mut slots, mut light, mut switched) = (Vec::new(), Vec::new(), Vec::new());
    for (.., strip) in strips {
        let mut slot = strip.slot;
        (slot.surface, slot.first) = (world.surfaces.len(), light.len());
        slots.push(slot);
        light.extend(strip.light);
        switched.push(strip.layers);
        world.surfaces.push(strip.surface);
    }
    let mut pages = [page::stack(&mut slots)];
    let base = world.lightmaps.len();
    let light = (&light[..], &switched[..]);
    let styled = page::write(&mut world.surfaces, &slots, light, (&mut pages, base));
    world.lightmaps.extend(pages.map(Arc::new));
    world.lightmap_styles.extend(styled);
}
