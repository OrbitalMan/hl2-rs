//! The ways the two sides of an opening go through a wall that bends. Where both faces of the
//! wall curve they splay evenly, mirrored about the middle of the opening; where one face is
//! straight they are square to it. All lines from side to side in between meet where the two
//! sides would, so every face in the opening is flat, under an arch too.

use super::sides::{Hole, Line, Wall};
use crate::geometry::{Facing, Rect};
use glam::{Vec2, Vec3};
use modkit_core::{Brush, Plane};

/// A face of a wall that strays less than this from the straight way across an opening is
/// straight there.
const STRAIGHT: f32 = 0.1;
/// The narrow end of an opening keeps at least this much of its width.
const NARROWEST: f32 = 0.75;
const NEAR: f32 = 0.01;

/// Which way a door in an opening turns out of it, across the wall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Swing {
    Lower,
    Higher,
    Both,
}

/// The sides of an opening, seen from above or along whatever the wall bends along: points are
/// (along the wall, across it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Splay {
    /// Where the opening is as wide as the file says: its lower and its higher end.
    pub ends: [Vec2; 2],
    /// The way of each side there, 1 long across the wall.
    pub ways: [Vec2; 2],
}

/// Where a line through an opening starts, and which way it goes: along, up and across.
#[derive(Clone, Copy)]
struct Ray {
    from: Vec3,
    way: Vec3,
}

impl Ray {
    fn at(self, t: f32) -> Vec3 {
        self.from + self.way * t
    }

    /// Where it meets a line, nearest to where it starts.
    fn meets(self, line: &Line) -> Vec3 {
        let (from, way) = (self.from, self.way);
        let mut best = None::<f32>;
        for (slope, (lo, hi)) in line.pieces() {
            let place = |x: f32| Vec2::splat(x);
            let rate = slope.at(place(from.x + way.x)) - slope.at(place(from.x));
            let t = (slope.at(place(from.x)) - from.z) / (way.z - rate);
            let x = from.x + way.x * t;
            if t.is_finite()
                && (lo - NEAR..=hi + NEAR).contains(&x)
                && best.is_none_or(|b| t.abs() < b.abs())
            {
                best = Some(t);
            }
        }
        self.at(best.unwrap_or(0.))
    }
}

fn normal_to(chord: Vec2) -> Vec2 {
    let n = Vec2::new(-chord.y, chord.x).normalize();
    n / n.y
}

impl Splay {
    /// The sides of an opening over `rect` of a wall, or none if they go straight through it.
    /// `middle` is where what stands in it does; nothing stands in a passage. The sides leave
    /// room for a leaf `half` as deep either way.
    pub(crate) fn of(
        wall: &Wall,
        rect: Rect,
        middle: Option<&Line>,
        (swing, half): (Option<Swing>, f32),
    ) -> Option<Self> {
        let bends = |line: &Line| !line.is_flat() && line.run() == 0;
        if !bends(&wall.front) || !bends(&wall.back) {
            return None;
        }
        let (low, high) = (rect.min.x, rect.max.x);
        let halfway = |x: f32| {
            let [front, back] = [&wall.front, &wall.back].map(|l| l.at(Vec2::splat(x)));
            (front + back) / 2.
        };
        let ends = [low, high].map(|x| {
            Vec2::new(
                x,
                middle.map_or_else(|| halfway(x), |m| m.at(Vec2::splat(x))),
            )
        });
        let mut sides = Self {
            ends,
            ways: [Vec2::Y; 2],
        };
        // Which part of each face it goes through depends on the way it goes.
        let mut turned = Vec2::Y;
        let mut bulge = 0.;
        for _ in 0..4 {
            sides.ways = [turned; 2];
            let faces = [&wall.front, &wall.back].map(|line| sides.face(line));
            let straight: Vec<Vec2> = faces.iter().filter(|f| f.straight).map(Face::way).collect();
            (turned, bulge) = match straight[..] {
                [way] => (way, 0.),
                [a, b] => ((a + b) / 2., 0.),
                _ => {
                    let across = faces[0].way() + faces[1].way();
                    let bulge = (faces[0].bulge + faces[1].bulge) / 2.;
                    (across / across.y, bulge)
                }
            };
        }
        let bent = middle.is_some_and(|m| !m.is_flat());
        if bulge != 0. && bent {
            // A window bends with its wall: evenly about the window itself.
            turned = normal_to(ends[1] - ends[0]);
        }
        if middle.is_none() {
            let centre = Vec2::new((low + high) / 2., halfway((low + high) / 2.));
            sides.ends = ends.map(|p| Vec2::new(p.x, centre.y - (p.x - centre.x) * turned.x));
        }
        let mut lean = bulge;
        for _ in 0..24 {
            sides.lean(turned, lean);
            let wide = ends[0].distance(ends[1]);
            let narrow = [&wall.front, &wall.back]
                .map(|line| sides.face(line).long)
                .into_iter()
                .fold(wide, f32::min);
            if narrow >= wide * NARROWEST {
                break;
            }
            lean *= 0.85;
        }
        if bulge != 0. {
            // A door is flat, and neither side may lean into its way: as evenly, they widen
            // to where it opens instead.
            let aslant = turned.x.atan().abs();
            match swing {
                Some(Swing::Higher) => sides.lean(turned, lean.max(aslant)),
                Some(Swing::Lower) => sides.lean(turned, lean.min(-aslant)),
                Some(Swing::Both) => sides.lean(turned, 0.),
                None => {}
            }
        }
        for (n, inward) in [(0, 1.), (1, -1f32)] {
            // They are as far apart as the leaf is wide where it is tightest.
            let lean = sides.ways[n].x * inward;
            if lean != 0. {
                sides.ends[n].y += half * lean.signum();
            }
        }
        let straight = sides.ways.iter().all(|way| way.x.abs() < 1e-3);
        (!straight).then_some(sides)
    }

    /// Has both sides lean `by` from the way between them, in radians: over 0 for apart towards
    /// the higher side across the wall.
    fn lean(&mut self, between: Vec2, by: f32) {
        self.ways = [-by, by].map(|by| {
            // Towards the higher end along the wall.
            let way = Vec2::from_angle(-by).rotate(between);
            way / way.y
        });
    }

    /// How a face of the wall is where the opening goes through it.
    fn face(&self, line: &Line) -> Face {
        let [a, b] = [0., 1.].map(|u| {
            let p = self.ray(u, 0., 0.).meets(line);
            Vec2::new(p.x, p.z)
        });
        let long = a.distance(b);
        let across = normal_to(b - a).normalize();
        let off = |x: f32| (Vec2::new(x, line.at(Vec2::splat(x))) - a).dot(across);
        let bends = line.joints().filter(|x| a.x < *x && *x < b.x);
        let straight = bends.map(off).all(|by| by.abs() < STRAIGHT);
        let middle = (a + b) / 2.;
        let ray = Ray {
            from: Vec3::new(middle.x, 0., middle.y),
            way: Vec3::new(across.x, 0., across.y),
        };
        let top = ray.meets(line);
        let rise = (Vec2::new(top.x, top.z) - middle).dot(across);
        Face {
            chord: b - a,
            long,
            straight,
            // Of the arc over that chord, half the angle it turns by.
            bulge: 2. * (2. * rise / long).atan(),
        }
    }

    /// The way through the opening from a place on it: `u` from its lower end (0) to its higher
    /// one (1), at height `up`, over or under where an arch starts at `spring`.
    fn ray(&self, u: f32, up: f32, spring: f32) -> Ray {
        let [a, b] = self.ends;
        let [first, second] = self.ways;
        let long = b - a;
        let closing = first.perp_dot(second) / long.perp_dot(second);
        let way = first - long * (closing * u);
        let from = a + long * u;
        let rise = (up - spring).max(0.);
        Ray {
            from: Vec3::new(from.x, up, from.y),
            way: Vec3::new(way.x, -rise * closing, way.y),
        }
    }

    /// The place `u` on the opening whose way goes through a point.
    fn place(&self, point: Vec2) -> f32 {
        let [a, b] = self.ends;
        let [first, second] = self.ways;
        let long = b - a;
        let closing = first.perp_dot(second) / long.perp_dot(second);
        let by = point - a;
        by.perp_dot(first) / (closing * by.perp_dot(long) + long.perp_dot(first))
    }

    /// How far a side ends past where a face of the wall does, if it goes further than the
    /// opening over `rect` itself.
    pub(crate) fn past(&self, wall: &Wall, rect: Rect) -> Option<f32> {
        let over = [&wall.front, &wall.back].map(|line| {
            let [low, high] = [0., 1.].map(|u| self.ray(u, 0., 0.).meets(line).x);
            let (from, to) = line.span();
            (from.min(rect.min.x) - low).max(high - to.max(rect.max.x))
        });
        Some(over[0].max(over[1])).filter(|past| *past > NEAR)
    }

    /// Where the middle of the opening is along the wall, at a depth across it.
    pub(crate) fn centre(&self, across: f32) -> f32 {
        let ray = self.ray(0.5, 0., 0.);
        ray.at((across - ray.from.z) / ray.way.z).x
    }
}

struct Face {
    /// From where the lower side meets it to where the higher one does.
    chord: Vec2,
    long: f32,
    straight: bool,
    /// How much it turns from the middle to either end, in radians: over 0 if its middle stands
    /// to the higher side across the wall.
    bulge: f32,
}

impl Face {
    fn way(&self) -> Vec2 {
        normal_to(self.chord)
    }
}

/// An opening with its splayed sides.
pub(super) struct Through<'a> {
    pub splay: Splay,
    pub hole: Hole,
    pub wall: &'a Wall,
}

impl Through<'_> {
    fn ray(&self, p: Vec2) -> Ray {
        let Rect { min, max } = self.hole.rect;
        let spring = self.hole.rise.map_or(f32::INFINITY, |rise| max.y - rise);
        let u = (p.x - min.x) / (max.x - min.x);
        self.splay.ray(u, p.y, spring.min(max.y))
    }

    fn world(&self, p: Vec3) -> Vec3 {
        let (a, b) = self.wall.facing.tangents();
        let mut v = Vec3::ZERO;
        (v[a], v[b], v[self.wall.facing.axis]) = (p.x, p.y, p.z);
        v
    }

    /// The way out of the side at the edge from `p` to `q`, and a point of it.
    fn edge(&self, p: Vec2, q: Vec2) -> (Vec3, Vec3) {
        let [first, second] = [p, q].map(|p| self.ray(p));
        // The two ways are in one plane; the longer sum is the less rounded.
        let normal = (second.from - first.from).cross(first.way + second.way);
        let out = Vec3::new(q.y - p.y, p.x - q.x, 0.);
        let normal = normal.normalize() * normal.dot(out).signum();
        (self.world(normal), self.world(first.from))
    }

    /// The inside of it between two planes across the wall.
    pub fn volume(&self, (lo, hi): (f32, f32), contents: u32) -> Option<Brush> {
        let outline = self.hole.outline();
        let mut planes = Vec::with_capacity(outline.len() + 2);
        for (i, &p) in outline.iter().enumerate() {
            let q = outline[(i + 1) % outline.len()];
            if p.distance_squared(q) < 1e-8 {
                continue;
            }
            let (normal, on) = self.edge(p, q);
            planes.push(Plane {
                normal,
                distance: normal.dot(on),
            });
        }
        let across = Vec3::AXES[self.wall.facing.axis];
        for (normal, distance) in [(across, hi), (-across, -lo)] {
            planes.push(Plane { normal, distance });
        }
        (lo < hi).then_some(Brush { planes, contents })
    }

    /// The corners of the side at the edge from `p` to `q`, front and back, at each bend of
    /// either; and the way it looks, into the opening.
    pub fn side(&self, p: Vec2, q: Vec2) -> (Vec<[Vec3; 2]>, Vec3) {
        let Rect { min, max } = self.hole.rect;
        let [from, to] = [p, q].map(|p| (p.x - min.x) / (max.x - min.x));
        let mut stops = vec![0., 1.];
        if (to - from).abs() > 1e-4 {
            let bends = self.bends().map(|u| (u - from) / (to - from));
            stops.extend(bends.filter(|t| 1e-3 < *t && *t < 1. - 1e-3));
        }
        stops.sort_by(f32::total_cmp);
        stops.dedup_by(|b, a| *b - *a < 1e-3);
        let rows = stops.into_iter().map(|t| {
            let ray = self.ray(p.lerp(q, t));
            [&self.wall.front, &self.wall.back].map(|line| self.world(ray.meets(line)))
        });
        (rows.collect(), -self.edge(p, q).0)
    }

    /// The places on the opening that are in line with a bend of either face.
    fn bends(&self) -> impl Iterator<Item = f32> + '_ {
        let lines = [&self.wall.front, &self.wall.back].into_iter();
        let bends = lines.flat_map(|l| l.joints().map(|x| Vec2::new(x, l.at(Vec2::splat(x)))));
        bends.map(|p| self.splay.place(p))
    }

    /// How far it goes at the faces of the wall: along it and up, and across.
    pub fn bounds(&self) -> (Rect, (f32, f32)) {
        let Rect { min, max } = self.hole.rect;
        let inside = self.bends().filter(|u| (0. ..=1.).contains(u));
        let along: Vec<f32> = inside.chain([0., 1.]).collect();
        let outline = self.hole.outline().into_iter();
        let bends = along
            .iter()
            .map(|u| Vec2::new(min.x + (max.x - min.x) * u, min.y));
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for p in outline.chain(bends) {
            for line in [&self.wall.front, &self.wall.back] {
                let at = self.ray(p).meets(line);
                (lo, hi) = (lo.min(at), hi.max(at));
            }
        }
        let rect = Rect {
            min: lo.truncate().min(min),
            max: hi.truncate().max(max),
        };
        (rect, (lo.z, hi.z))
    }
}

/// The part of a frame or a casing about `origin` that is inside an opening.
pub(crate) struct Within {
    planes: Vec<Plane>,
}

impl Within {
    /// Of an opening whose sides splay; what stands in any other fits it as it is.
    pub fn of(wall: &Wall, hole: Hole, origin: Vec3) -> Option<Self> {
        let through = hole.splay.map(|splay| Through { splay, hole, wall })?;
        let mut planes = through.volume((-1., 1.), 1)?.planes;
        // Not its ends: a frame has its own.
        planes.truncate(planes.len() - 2);
        for p in &mut planes {
            p.distance -= p.normal.dot(origin);
        }
        Some(Self { planes })
    }

    pub fn planes(&self) -> &[Plane] {
        &self.planes
    }

    /// How much wider something `half` deep either way has to be made to reach the sides.
    pub fn more(&self, half: f32, facing: Facing) -> f32 {
        let leans = self.planes.iter().map(|p| {
            let n = p.normal[facing.axis];
            n.abs() / (1. - n * n).sqrt()
        });
        leans.fold(0., f32::max) * half + 0.5
    }
}

#[cfg(test)]
mod tests;
