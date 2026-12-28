//! The space behind a wall of the map, whichever way the wall faces: how far in there is nothing,
//! and what comes then.

use crate::compose::BLOCKS;
use crate::geometry::Aabb;
use glam::{Vec2, Vec3};
use hl2_map_edit::brush;
use hl2_map_edit::command::tenth;
use modkit_core::World;

/// Farthest the space behind a wall is measured.
pub(crate) const DEEP: f32 = 512.;
/// It is measured every `CELL` units along and up, `STEP` deep at a time.
const CELL: f32 = 16.;
const STEP: f32 = 8.;
/// A storey, floor to ceiling.
pub(crate) const STOREY: f32 = 128.;

/// Farthest the ground is looked for under a wall.
const GROUND: f32 = 1024.;

/// A wall as somebody in front of it sees it.
#[derive(Clone, Debug)]
pub(crate) struct Face {
    /// Its bottom left corner.
    pub corner: Vec3,
    pub right: Vec3,
    /// Away from whoever looks at it.
    pub inward: Vec3,
    pub size: Vec2,
    /// How far behind the plane the wall itself is, as (`x`, inset) from left to right; empty for
    /// a flat one.
    pub profile: Vec<[f32; 2]>,
}

/// What stands behind a piece of wall: how far in, and what.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Behind {
    pub depth: f32,
    pub what: &'static str,
}

/// A stretch of a storey, from `x` to `to` along the wall, with the same space behind it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Run {
    pub x: f32,
    pub to: f32,
    pub behind: Behind,
}

impl Face {
    /// The world point `depth` behind the plane at `(x, y)` on the wall.
    pub fn inside(&self, at: Vec2, depth: f32) -> Vec3 {
        self.corner + self.right * at.x + Vec3::Z * at.y + self.inward * depth
    }

    /// How far behind the plane the wall is at `x`.
    fn inset(&self, x: f32) -> f32 {
        let after = self.profile.iter().position(|[at, _]| *at >= x);
        match (after, self.profile.as_slice()) {
            (_, []) => 0.,
            (Some(0), [first, ..]) => first[1],
            (None, [.., last]) => last[1],
            (Some(i), p) => {
                let ([a, from], [b, to]) = (p[i - 1], p[i]);
                from + (to - from) * (x - a) / (b - a).max(1e-3)
            }
        }
    }
}

/// A brush, by its box and, where it is no box, its planes.
struct Block {
    around: Aabb,
    odd: Option<usize>,
    sky: bool,
}

impl Block {
    fn contains(&self, world: &World, p: Vec3) -> bool {
        let inside = |i: usize| {
            let mut planes = world.brushes[i].planes.iter();
            planes.all(|plane| plane.normal.dot(p) <= plane.distance)
        };
        self.around.contains(p) && self.odd.is_none_or(inside)
    }
}

/// What the map uses, for walls to be measured against.
pub(crate) struct Used<'a> {
    world: &'a World,
    blocks: Vec<Block>,
}

/// What is already used behind one wall.
pub(crate) struct Space<'a> {
    used: &'a Used<'a>,
    near: Vec<&'a Block>,
    /// The solid sky around a map is no obstacle.
    past_the_sky: bool,
}

impl<'a> Used<'a> {
    pub fn of(world: &'a World) -> Self {
        let blocks = world.brushes.iter().enumerate().filter_map(|(i, brush)| {
            let around = Aabb::enclosing(brush)?;
            let materials = world.brush_side_materials.get(i);
            let sky = materials.is_some_and(|m| m.iter().any(|m| hl2_map_edit::sky::is_sky(m)));
            (sky || brush.contents & BLOCKS != 0).then(|| Block {
                around,
                odd: brush::bounds(world, i).is_none().then_some(i),
                sky,
            })
        });
        Self {
            world,
            blocks: blocks.collect(),
        }
    }

    pub fn behind(&'a self, face: &Face) -> Space<'a> {
        let corners = [Vec2::ZERO, face.size, face.size.with_x(0.)];
        let corners = corners.map(|at| [face.inside(at, 0.), face.inside(at, DEEP)]);
        let all = corners.as_flattened().iter().copied();
        let region = Aabb {
            min: all.clone().fold(Vec3::INFINITY, Vec3::min) - STOREY,
            max: all.fold(Vec3::NEG_INFINITY, Vec3::max) + STOREY,
        };
        let near = self.blocks.iter().filter(|b| {
            b.around.min.cmplt(region.max).all() && b.around.max.cmpgt(region.min).all()
        });
        Space {
            used: self,
            near: near.collect(),
            past_the_sky: false,
        }
    }
}

impl Space<'_> {
    /// The same space, with the solid sky in it taken for free.
    #[cfg(any(test, feature = "survey"))]
    pub fn past_the_sky(self) -> Self {
        Self {
            past_the_sky: true,
            ..self
        }
    }

    /// Whether a part of the sky is in the box around two points.
    #[cfg(any(test, feature = "survey"))]
    pub fn sky_between(&self, a: Vec3, b: Vec3) -> bool {
        let (min, max) = (a.min(b), a.max(b));
        let mut sky = self.near.iter().filter(|b| b.sky);
        sky.any(|b| b.around.min.cmplt(max).all() && b.around.max.cmpgt(min).all())
    }

    /// Whether brushes of the wall itself are behind any of some places on it, for an opening to
    /// cut; if so, whether all of them are boxes.
    #[cfg(any(test, feature = "survey"))]
    pub fn walled(&self, face: &Face, places: &[Vec2]) -> Option<bool> {
        let world = self.used.world;
        let points: Vec<Vec3> = { places.iter() }
            .flat_map(|at| {
                [1., 5., 10., 15.].map(|depth| face.inside(*at, face.inset(at.x) + depth))
            })
            .collect();
        let met =
            { self.near.iter() }.filter(|b| !b.sky && points.iter().any(|p| b.contains(world, *p)));
        met.map(|b| b.odd.is_none()).reduce(|a, b| a && b)
    }

    /// What uses a point, if anything: a room must not reach it.
    pub fn used(&self, p: Vec3) -> Option<&'static str> {
        let world = self.used.world;
        if world.opened.iter().any(|o| o.contains(p)) {
            return Some("what an edit built");
        }
        let mut near = self.near.iter();
        if !self.past_the_sky && near.any(|b| b.sky && b.contains(world, p)) {
            return Some("the sky");
        }
        let map = world.lighting.as_deref()?;
        let leaf = map.leaf_at(p)?;
        // A brush too small to bound the map's open space lies in it.
        let open = map.leaves[leaf].contents & brush::SOLID as i32 == 0
            && !{ self.near.iter() }.any(|b| b.contains(world, p));
        open.then_some("the map's own space")
    }

    pub fn at(&self, face: &Face, at: Vec2) -> Behind {
        let used = |depth: f32| self.used(face.inside(at, depth));
        let mut depth = face.inset(at.x) + STEP / 2.;
        while depth < DEEP {
            if let Some(what) = used(depth) {
                let (mut free, mut met) = ((depth - STEP).max(0.), depth);
                while met - free > 0.5 {
                    let middle = (free + met) / 2.;
                    match used(middle) {
                        Some(_) => met = middle,
                        None => free = middle,
                    }
                }
                let depth = met.floor();
                return Behind { depth, what };
            }
            depth += STEP;
        }
        Behind {
            depth: DEEP,
            what: "still nothing",
        }
    }

    /// The storey that stands on `floor` along the wall, each place as deep as its shallowest.
    pub fn runs(&self, face: &Face, floor: f32) -> Vec<Run> {
        // Every `CELL` units and at both ends, just inside them.
        let places = |length: f32| {
            let inner = (1..).map(|n| n as f32 * CELL);
            let inner = inner.take_while(move |v| *v < length - 1.);
            let ends = (1., length - 1.);
            std::iter::once(ends.0).chain(inner).chain([ends.1])
        };
        let height = STOREY.min(face.size.y - floor);
        let columns = places(face.size.x).filter_map(|x| {
            let at = places(height).map(|y| self.at(face, Vec2::new(x, floor + y)));
            let shallowest = at.min_by(|a, b| a.depth.total_cmp(&b.depth))?;
            Some((x, shallowest))
        });
        let columns: Vec<(f32, Behind)> = columns.collect();
        let mut runs: Vec<Run> = Vec::new();
        for pair in columns.windows(2) {
            let [(from, a), (to, b)] = [pair[0], pair[1]];
            let behind = if a.depth <= b.depth { a } else { b };
            match runs.last_mut() {
                Some(last) if last.behind == behind => last.to = to,
                _ => runs.push(Run {
                    x: from,
                    to,
                    behind,
                }),
            }
        }
        if let Some(first) = runs.first_mut() {
            first.x = 0.;
        }
        if let Some(last) = runs.last_mut() {
            last.to = tenth(face.size.x);
        }
        runs
    }
}

/// The height of the ground under a point: the first brush or terrain below it.
pub(crate) fn ground(world: &World, picker: &brush::Picker, from: Vec3) -> Option<f32> {
    let brush = picker.hit((from, -Vec3::Z), GROUND).map(|h| h.point.z);
    let terrain = world.terrain.iter().flat_map(|s| {
        let corners = s.indices.as_chunks::<3>().0.iter();
        corners.map(|t| t.map(|i| s.vertices[i as usize].position))
    });
    let under = terrain.filter_map(|t| {
        let flat = t.map(|p| p.with_z(0.));
        // An upright piece of terrain is under nothing.
        if (flat[1] - flat[0]).cross(flat[2] - flat[0]).z.abs() < 1e-3 {
            return None;
        }
        let w = hl2_map_edit::baked::weights(flat, from.with_z(0.));
        let z: f32 = t.iter().zip(w).map(|(p, w)| p.z * w).sum();
        (w.iter().all(|w| *w >= 0.) && z <= from.z).then_some(z)
    });
    under.chain(brush).reduce(f32::max)
}
