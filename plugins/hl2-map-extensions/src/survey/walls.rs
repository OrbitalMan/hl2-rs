//! The walls of a map, from the faces a player sees: flat pieces of one height and look, and the
//! narrow ones that turn a corner together.

use crate::geometry::Rect;
use glam::{Vec2, Vec3};
use modkit_core::{Surface, World};
use std::collections::BTreeMap;

/// A door or a cornice between two faces of one wall takes no more than this.
const APART: f32 = 24.;
/// A narrower strip of another look belongs to the wall beside it.
const STRIP: f32 = 32.;
/// The smallest wall worth a facade: a door and what is around it.
pub(super) const LEAST: Vec2 = Vec2::new(64., 96.);
/// The narrowest wall that is part of a curve, and the widest.
const FACET: [f32; 2] = [12., 96.];
/// How much of a wide wall beside a curve is shown with it.
const BESIDE: f32 = 48.;
/// Degrees from one wall of a curve to the next, and from its middle to its ends.
const TURN: [f32; 2] = [3., 50.];
const SWEEP: f32 = 60.;
/// The farthest a curve goes back: the room behind it starts at most 64 behind its foremost point.
const INSET: f32 = 48.;

/// The way a wall faces.
#[derive(Clone, Copy, Debug)]
pub(super) struct Basis {
    pub out: Vec3,
    pub right: Vec3,
}

impl Basis {
    pub fn facing(out: Vec3) -> Self {
        // Walls along the map's axes come out exact.
        let snap = |v: f32| if v.abs() < 1e-4 { 0. } else { v };
        let out = Vec3::new(snap(out.x), snap(out.y), 0.).normalize();
        let right = Vec3::new(-out.y, out.x, 0.);
        Self { out, right }
    }

    /// A point as distance right and up, from the map's origin, and out.
    pub fn place(&self, p: Vec3) -> (Vec2, f32) {
        (Vec2::new(p.dot(self.right), p.z), p.dot(self.out))
    }

    pub fn world(&self, at: Vec2, out: f32) -> Vec3 {
        self.right * at.x + self.out * out + Vec3::Z * at.y
    }

    /// From 0 to below 360: 0 is +x, 90 is +y.
    pub fn degrees(&self) -> f32 {
        self.out.y.atan2(self.out.x).to_degrees().rem_euclid(360.)
    }
}

/// Where a texture is on a wall: its coordinates at the origin of [`Basis::place`], and their
/// change per unit right and up.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mapping {
    pub at: Vec2,
    pub right: Vec2,
    pub up: Vec2,
}

/// A triangle of a wall, by the box around it: those of a rectangle have the same one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Face<'a> {
    pub material: &'a str,
    pub rect: Rect,
    pub mapping: Mapping,
}

/// All faces in one plane.
#[derive(Clone, Debug)]
pub(super) struct Plane<'a> {
    pub basis: Basis,
    pub out: f32,
    pub faces: Vec<Face<'a>>,
}

/// A piece of wall in one plane.
#[derive(Clone, Debug)]
pub(super) struct Wall<'a> {
    pub basis: Basis,
    pub out: f32,
    pub rect: Rect,
    pub faces: Vec<Face<'a>>,
    /// What most of it looks like.
    pub look: String,
}

impl Wall<'_> {
    pub fn size(&self) -> Vec2 {
        self.rect.max - self.rect.min
    }

    /// Its left or right edge, seen from above.
    pub fn end(&self, right: bool) -> Vec3 {
        let x = if right {
            self.rect.max.x
        } else {
            self.rect.min.x
        };
        self.basis.world(Vec2::new(x, 0.), self.out)
    }
}

pub(super) fn overlap(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[1].min(b[1]) - a[0].max(b[0])
}

pub(super) fn near(a: Rect, b: Rect, gap: f32) -> bool {
    (a.min - gap).cmple(b.max).all() && (b.min - gap).cmple(a.max).all()
}

pub(super) fn joined(a: Rect, b: Rect) -> Rect {
    Rect {
        min: a.min.min(b.min),
        max: a.max.max(b.max),
    }
}

/// The name of a material without its folders, the probe the map's compiler added to it and the
/// letter of its variant: the walls of one building share it.
pub(super) fn look(material: &str) -> String {
    let name = plain(material).rsplit('/').next().unwrap_or_default();
    let bare = name.trim_end_matches(|c: char| c.is_ascii_lowercase());
    let numbered = bare.ends_with(|c: char| c.is_ascii_digit());
    if numbered { bare } else { name }.to_owned()
}

/// A material as it is installed: `maps/<map>/<material>_<x>_<y>_<z>` is the compiler's copy.
pub(super) fn plain(material: &str) -> &str {
    let Some(own) = material.strip_prefix("maps/") else {
        return material;
    };
    let own = own.split_once('/').map_or(own, |(_, own)| own);
    let mut parts = own.rsplitn(4, '_');
    let probe = parts.by_ref().take(3).all(|n| n.parse::<i32>().is_ok());
    parts.next().filter(|_| probe).unwrap_or(own)
}

fn face<'a>(surface: &'a Surface, corners: &[u32], basis: Basis) -> Option<(Face<'a>, f32)> {
    let v = [0, 1, 2].map(|i| &surface.vertices[corners[i] as usize]);
    let p = v.map(|v| basis.place(v.position));
    let (a, b) = (p[1].0 - p[0].0, p[2].0 - p[0].0);
    let turn = a.perp_dot(b);
    if turn.abs() < 1e-3 {
        return None;
    }
    let (s, t) = (v[1].uv - v[0].uv, v[2].uv - v[0].uv);
    let right = (s * b.y - t * a.y) / turn;
    let up = (t * a.x - s * b.x) / turn;
    let rect = Rect {
        min: p[0].0.min(p[1].0).min(p[2].0),
        max: p[0].0.max(p[1].0).max(p[2].0),
    };
    let face = Face {
        material: &surface.material,
        rect,
        mapping: Mapping {
            at: v[0].uv - right * p[0].0.x - up * p[0].0.y,
            right,
            up,
        },
    };
    Some((face, p[0].1))
}

/// The planes of a map's upright faces. The 3D skybox, the sky and what is not drawn are no walls.
pub(super) fn planes(world: &World) -> Vec<Plane<'_>> {
    let shown = |s: &&Surface| !s.background && hl2_map_edit::brush::is_shown(&s.material);
    let mut found = Vec::new();
    for surface in world.surfaces.iter().filter(shown) {
        for corners in surface.indices.as_chunks::<3>().0 {
            let p = corners.map(|i| surface.vertices[i as usize].position);
            // A map's faces wind clockwise as seen from the front.
            let normal = (p[2] - p[0]).cross(p[1] - p[0]);
            let twice = normal.length();
            if twice > 2. && normal.z.abs() < 0.01 * twice {
                found.push((twice, normal / twice, surface, corners));
            }
        }
    }
    // The largest say most exactly how a plane lies.
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut planes: Vec<Plane> = Vec::new();
    let mut by_degree: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
    for (_, normal, surface, corners) in found {
        let own = Basis::facing(normal);
        let degree = own.degrees().round() as i32;
        let near = (degree - 1..=degree + 1).flat_map(|d| {
            let known = by_degree.get(&d.rem_euclid(360));
            known.into_iter().flatten().copied()
        });
        let p = corners.map(|i| surface.vertices[i as usize].position);
        let flush = |i: &usize| {
            let plane = &planes[*i];
            { p.iter() }.all(|p| (p.dot(plane.basis.out) - plane.out).abs() < 0.2)
        };
        let known = { near }.find(flush);
        let basis = known.map_or(own, |i| planes[i].basis);
        let Some((face, out)) = face(surface, corners, basis) else {
            continue;
        };
        match known {
            Some(i) => planes[i].faces.push(face),
            None => {
                let degree = degree.rem_euclid(360);
                by_degree.entry(degree).or_default().push(planes.len());
                let faces = vec![face];
                planes.push(Plane { basis, out, faces });
            }
        }
    }
    planes
}

/// Lists of what touches, by a rule that holds both ways.
pub(super) fn groups(count: usize, touch: impl Fn(usize, usize) -> bool) -> Vec<Vec<usize>> {
    let mut left: Vec<usize> = (0..count).collect();
    let mut groups = Vec::new();
    while let Some(first) = left.pop() {
        let mut group = vec![first];
        let mut done = 0;
        while let Some(&from) = group.get(done) {
            done += 1;
            left.retain(|&other| {
                let joins = touch(from, other);
                if joins {
                    group.push(other);
                }
                !joins
            });
        }
        group.sort_unstable();
        groups.push(group);
    }
    groups
}

/// Stretches of a wall along `x` with one look and one height.
struct Stretch {
    x: [f32; 2],
    look: String,
    top: f32,
}

fn stretches(faces: &[Face]) -> Vec<Stretch> {
    let mut xs: Vec<f32> = { faces.iter() }
        .flat_map(|f| [f.rect.min.x, f.rect.max.x])
        .collect();
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| *a - *b < 0.5);
    let mut out: Vec<Stretch> = Vec::new();
    for pair in xs.windows(2) {
        let x = [pair[0], pair[1]];
        let middle = (x[0] + x[1]) / 2.;
        let here = { faces.iter() }.filter(|f| (f.rect.min.x..f.rect.max.x).contains(&middle));
        let mut looks: BTreeMap<String, f32> = BTreeMap::new();
        let mut top = f32::NEG_INFINITY;
        for face in here {
            *looks.entry(look(face.material)).or_default() += face.rect.max.y - face.rect.min.y;
            top = top.max(face.rect.max.y);
        }
        let most = looks.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
        match (out.last_mut(), most) {
            (Some(last), None) => last.x[1] = x[1],
            (_, None) => {}
            (Some(last), Some((look, _))) if last.look == look && (last.top - top).abs() < 1. => {
                last.x[1] = x[1];
            }
            (_, Some((look, _))) => out.push(Stretch { x, look, top }),
        }
    }
    // What is too narrow to stand by itself goes with its neighbour.
    while let Some(i) = { out.iter() }.position(|s| s.x[1] - s.x[0] < STRIP) {
        if out.len() == 1 {
            break;
        }
        let strip = out.remove(i);
        let to = &mut out[i.saturating_sub(1)];
        to.x = [to.x[0].min(strip.x[0]), to.x[1].max(strip.x[1])];
        let twin = |a: &Stretch, b: &Stretch| a.look == b.look && (a.top - b.top).abs() < 1.;
        if i > 0 && i < out.len() && twin(&out[i - 1], &out[i]) {
            out[i - 1].x[1] = out.remove(i).x[1];
        }
    }
    out
}

/// The walls in a plane, small ones too.
pub(super) fn walls<'a>(plane: &Plane<'a>) -> Vec<Wall<'a>> {
    let faces = &plane.faces;
    let touch = |a: usize, b: usize| near(faces[a].rect, faces[b].rect, APART);
    let mut out = Vec::new();
    for group in groups(faces.len(), touch) {
        let own: Vec<Face> = group.into_iter().map(|i| faces[i]).collect();
        for Stretch { x, look, .. } in stretches(&own) {
            let within = |f: &&Face| overlap([f.rect.min.x, f.rect.max.x], x) > 1.;
            let faces: Vec<Face> = own.iter().filter(within).copied().collect();
            let Some(all) = faces.iter().map(|f| f.rect).reduce(joined) else {
                continue;
            };
            out.push(Wall {
                basis: plane.basis,
                out: plane.out,
                rect: Rect {
                    min: Vec2::new(x[0], all.min.y),
                    max: Vec2::new(x[1], all.max.y),
                },
                faces,
                look,
            });
        }
    }
    out
}

/// Runs of narrow walls that turn a corner together, each from left to right, with a piece of the
/// wide wall at either end; and the walls in none of them.
pub(super) fn curves<'a>(walls: Vec<Wall<'a>>) -> (Vec<Vec<Wall<'a>>>, Vec<Wall<'a>>) {
    let tall = |w: &Wall| w.size().y >= LEAST.y && w.size().x >= FACET[0];
    let next = |a: &Wall<'a>| {
        let follows = |b: &&(usize, &Wall<'a>)| {
            let turn = a.basis.out.angle_between(b.1.basis.out).to_degrees();
            let level = |w: &Wall| [w.rect.min.y, w.rect.max.y];
            tall(b.1)
                && (TURN[0]..TURN[1]).contains(&turn)
                && a.end(true).distance(b.1.end(false)) < 2.
                && overlap(level(a), level(b.1)) >= LEAST.y / 2.
        };
        let all: Vec<_> = walls.iter().enumerate().collect();
        all.iter().find(follows).map(|(i, _)| *i)
    };
    let nexts: Vec<Option<usize>> = { walls.iter() }
        .map(|w| tall(w).then(|| next(w)).flatten())
        .collect();
    let narrow = |i: usize| walls[i].size().x <= FACET[1];
    let before = |i: usize| nexts.iter().position(|n| *n == Some(i));
    let mut taken = vec![false; walls.len()];
    let mut curves = Vec::new();
    for start in 0..walls.len() {
        let linked = nexts[start].is_some() || before(start).is_some();
        if taken[start] || !narrow(start) || !linked || !tall(&walls[start]) {
            continue;
        }
        let mut run = vec![start];
        while let Some(i) = before(run[0]).filter(|i| narrow(*i) && !run.contains(i)) {
            run.insert(0, i);
        }
        while let Some(i) = nexts[run[run.len() - 1]].filter(|i| narrow(*i) && !run.contains(i)) {
            run.push(i);
        }
        run.iter().for_each(|i| taken[*i] = true);
        let part = |i: usize, right: bool| {
            let mut wall = walls[i].clone();
            match right {
                true => wall.rect.min.x = wall.rect.min.x.max(wall.rect.max.x - BESIDE),
                false => wall.rect.max.x = wall.rect.max.x.min(wall.rect.min.x + BESIDE),
            }
            wall
        };
        let first = before(run[0]).filter(|i| !run.contains(i));
        let last = nexts[run[run.len() - 1]].filter(|i| !run.contains(i));
        let mut curve: Vec<Wall> = first.map(|i| part(i, true)).into_iter().collect();
        curve.extend(run.iter().map(|i| walls[*i].clone()));
        curve.extend(last.map(|i| part(i, false)));
        curves.push(curve);
    }
    let rest = walls.into_iter().zip(taken);
    let rest = rest.filter(|(_, taken)| !taken).map(|(w, _)| w);
    (curves, rest.collect())
}

/// A curve as one wall with a profile, as seen by somebody who faces `basis`: the plane of its
/// foremost point, its box, and its bends as (distance right, inset). `None` if nothing of it can
/// be seen that way.
pub(super) fn profile(curve: &[Wall], basis: Basis) -> Option<(f32, Rect, Vec<[f32; 2]>)> {
    let seen = |w: &&Wall| w.basis.out.angle_between(basis.out).to_degrees() <= SWEEP;
    let middle = curve
        .iter()
        .position(|w| w.basis.out.dot(basis.out) > 0.9999);
    let middle = middle.unwrap_or(curve.len() / 2);
    let from = curve[..middle].iter().rposition(|w| !seen(&w));
    let to = curve[middle..].iter().position(|w| !seen(&w));
    let shown = &curve[from.map_or(0, |i| i + 1)..to.map_or(curve.len(), |i| middle + i)];
    let mut points: Vec<(f32, f32)> = Vec::new();
    for wall in shown {
        for right in [false, true] {
            let (at, out) = basis.place(wall.end(right));
            if points.last().is_none_or(|(x, _)| at.x - x > 0.5) {
                points.push((at.x, out));
            }
        }
    }
    let out = points.iter().map(|p| p.1).fold(f32::MIN, f32::max);
    // The ends go no farther back than an opening reaches.
    for _ in 0..2 {
        while let [.., (x, b), (to, a)] = points.as_mut_slice()
            && *a < out - INSET
        {
            if *b <= out - INSET {
                points.pop();
                continue;
            }
            *to = *x + (*to - *x) * (*b - out + INSET) / (*b - *a);
            *a = out - INSET;
        }
        points.reverse();
    }
    let [first, .., last] = points.as_slice() else {
        return None;
    };
    let low = shown.iter().map(|w| w.rect.min.y).fold(f32::MIN, f32::max);
    let high = shown.iter().map(|w| w.rect.max.y).fold(f32::MAX, f32::min);
    let rect = Rect {
        min: Vec2::new(first.0, low),
        max: Vec2::new(last.0, high),
    };
    let bends = points.iter().map(|(x, at)| [x - first.0, out - at]);
    (high - low >= LEAST.y).then(|| (out, rect, bends.collect()))
}
