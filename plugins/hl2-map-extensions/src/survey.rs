//! `map_ext template`: the buildings of an installed map as a map file would name them. Their
//! facades, storeys, doors and windows, and the free space behind each wall, all measured at once
//! so that nobody has to stand in front of a wall to extend it. What is only likely is marked.

mod built;
mod drawn;
#[cfg(any(test, feature = "survey"))]
pub mod installed;
pub mod store;
mod storeys;
mod tell;
#[cfg(any(test, feature = "bevy"))]
pub(crate) use tell::taken_over;
#[cfg(test)]
mod tests;
mod walls;

use crate::behind::{Face, Space, Used};
use crate::geometry::Rect;
use built::Thing;
pub use drawn::{Drawn, Picture, windows};
use glam::{Vec2, Vec3};
use hl2_map_edit::brush::Picker;
use modkit_core::World;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use tell::{Taken, taken};
use walls::{Basis, Wall};

/// Changes when the same map gives another survey, so that stored ones are made again.
pub const VERSION: u32 = 2;
/// A wall is out of doors if the sky is over most places in front of it, this far away. A cornice
/// may be over the first, and the second beyond the street's other side.
const FRONT: [f32; 2] = [24., 72.];
/// How far up the sky is looked for, and away from a wall for a place to see it from.
const SKY: f32 = 8192.;
/// Walls farther than this from every walk node are scenery.
const SCENERY: f32 = 1024.;

/// What the survey asks of the installed content.
pub trait Looks {
    /// What the texture of a material shows.
    fn picture(&self, material: &str) -> Picture;
    /// The box around a model.
    fn model(&self, model: &str) -> Option<(Vec3, Vec3)>;
}

/// The buildings of one map.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Survey {
    pub game: String,
    pub map: String,
    /// The generator's version and the map file it read.
    pub version: u32,
    pub source: String,
    pub notes: Vec<String>,
    /// Walls left out: nothing fits behind them and nothing is on them, or nobody gets near.
    pub skipped: usize,
    pub buildings: Vec<Building>,
}

/// Facades of one look that touch, in one coordinate system.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Building {
    pub building_id: String,
    /// Of a building that does not stand along the map's axes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose: Option<[f32; 3]>,
    /// What most of its walls are made of.
    pub look: String,
    pub outdoors: bool,
    pub facades: Vec<Facade>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Facade {
    pub facade_id: String,
    pub corner: [f32; 3],
    pub facing: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile: Vec<[f32; 2]>,
    /// The nearest place where characters walk.
    pub walk: f32,
    /// An eye in front of it: x, y, z, yaw, pitch, in the map.
    pub view: [f32; 5],
    pub openings: Vec<Found>,
    /// Parts of the wall behind something else: x, y, width, height.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covered: Vec<[f32; 4]>,
    /// Brushes to be cut are no boxes, as where a corner is mitred. Only a building with a `pose`
    /// cuts those, if only `[0, 0, 0]`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub beveled: bool,
    /// Materials with something drawn on them that could not be measured.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsure: Vec<String>,
    pub storeys: Vec<Storey>,
    /// What somebody found out about it besides.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// A door, a window or a gap on a facade.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Found {
    /// What a map file names it by: `window_63_202`, by where it was found. It stays when its
    /// numbers are corrected.
    #[serde(default)]
    pub id: String,
    pub what: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub arched: bool,
    pub from: String,
    /// False for a guess: look at it before relying on it.
    pub certain: bool,
    /// The wall has a hole there already: there is nothing to cut.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Storey {
    /// Floor and ceiling, in the map.
    pub z: [f32; 2],
    /// What says that there is a floor: `door` and `picture` are read off the wall and `ground`
    /// is its foot; `guess` is a storey's height, or the usual one of a sill under a window.
    pub from: String,
    pub behind: Vec<Stretch>,
    /// The left edge of a new door in the bare wall, where one fits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub door: Option<f32>,
    /// The largest room that fits, in the building's coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<Room>,
}

/// The free depth behind a wall from `x` to `to`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Stretch {
    pub x: f32,
    pub to: f32,
    pub depth: f32,
    pub then: String,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Room {
    pub min: [f32; 2],
    pub max: [f32; 2],
    /// It takes a part of the solid sky around the map. That works, but look at it from outside.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sky: bool,
}

/// A thousandth of a unit is enough to paste, and what all but lies on an eighth is meant to.
pub(crate) fn fine(v: f32) -> f32 {
    let eighth = (v * 8.).round() / 8.;
    let v = match (v - eighth).abs() < 0.02 {
        true => eighth,
        false => (v * 1000.).round() / 1000.,
    };
    if v == 0. { 0. } else { v }
}

impl Found {
    fn new(what: &str, rect: Rect, corner: Vec2, from: String) -> Self {
        let (at, size) = (rect.min - corner, rect.max - rect.min);
        Self::at(what, [at.x, at.y, size.x, size.y], from)
    }

    /// `x`, `y`, width and height on its facade.
    pub(crate) fn at(what: &str, rect: [f32; 4], from: String) -> Self {
        let [x, y, width, height] = rect.map(fine);
        Self {
            id: Self::id(what, x, y),
            what: what.to_owned(),
            x,
            y,
            width,
            height,
            arched: false,
            from,
            certain: true,
            open: false,
        }
    }
}

/// From the ground up, then from the left.
fn in_order(openings: &mut [Found]) {
    openings.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
}

impl Found {
    fn id(what: &str, x: f32, y: f32) -> String {
        let [x, y] = [x, y].map(|v| v.round() as i32);
        format!("{}_{x}_{y}", what.replace(' ', "_"))
    }

    /// Places all over it.
    fn places(&self) -> Vec<Vec2> {
        let parts = [[0.5, 0.5], [0.1, 0.1], [0.9, 0.1], [0.1, 0.9], [0.9, 0.9]];
        let at = |[x, y]: [f32; 2]| Vec2::new(self.x + self.width * x, self.y + self.height * y);
        parts.map(at).to_vec()
    }

    /// What of it is on a facade of this size; `None` if it is mostly beside it. Less than it
    /// was is a guess.
    fn within(self, size: Vec2) -> Option<Self> {
        let (min, max) = (
            Vec2::new(self.x, self.y),
            Vec2::new(self.x + self.width, self.y + self.height),
        );
        let middle = (min + max) / 2.;
        let on = middle.cmpge(Vec2::ZERO).all() && middle.cmple(size).all();
        let (low, high) = (min.max(Vec2::ZERO), max.min(size));
        let lost = (low - min).max(max - high).max_element();
        on.then(|| Self {
            id: Self::id(&self.what, fine(low.x), fine(low.y)),
            x: fine(low.x),
            y: fine(low.y),
            width: fine(high.x - low.x),
            height: fine(high.y - low.y),
            certain: self.certain && lost <= 2.,
            ..self
        })
    }
}

/// A wall to be told as a facade.
struct Front<'a> {
    basis: Basis,
    out: f32,
    rect: Rect,
    profile: Vec<[f32; 2]>,
    look: String,
    /// The flat walls it is made of.
    parts: Vec<Wall<'a>>,
    windows: Vec<drawn::Window>,
}

/// What the whole map gives to each facade.
struct Site<'a> {
    world: &'a World,
    used: Used<'a>,
    picker: Picker<'a>,
    things: Vec<Thing>,
    /// Where characters walk.
    walks: Vec<Vec3>,
    pictures: BTreeMap<String, Picture>,
}

impl<'a> Site<'a> {
    fn of(world: &'a World, looks: &dyn Looks, planes: &[walls::Plane]) -> Self {
        let faces = planes.iter().flat_map(|p| &p.faces);
        let materials: BTreeSet<&str> = faces.map(|f| walls::plain(f.material)).collect();
        let pictures = materials
            .into_iter()
            .map(|m| (m.to_owned(), looks.picture(m)));
        let walks = world.entities.iter().filter(|e| {
            matches!(
                e.class(),
                "info_node" | "info_node_hint" | "info_player_start"
            )
        });
        Self {
            world,
            used: Used::of(world),
            picker: Picker::new(world, hl2_map_edit::brush::VISIBLE),
            things: built::things(world, looks),
            walks: walks.map(|e| e.origin()).collect(),
            pictures: pictures.collect(),
        }
    }

    fn windows(&self, wall: &Wall) -> Vec<drawn::Window> {
        const NOTHING: &Picture = &Picture {
            windows: Vec::new(),
            unsure: false,
        };
        drawn::on_faces(&wall.faces, |m| {
            self.pictures.get(walls::plain(m)).unwrap_or(NOTHING)
        })
    }

    /// The distance from a wall to the nearest place where characters walk.
    fn walk(&self, front: &Front) -> f32 {
        let away = self.walks.iter().map(|p| {
            let (at, out) = front.basis.place(*p);
            let near = at.clamp(front.rect.min, front.rect.max);
            // What is behind a wall walks past another one.
            let out = out - front.out;
            let behind = if out < -1. { SCENERY } else { 0. };
            Vec3::new(at.x - near.x, at.y - near.y, out).length() + behind
        });
        away.fold(f32::INFINITY, f32::min)
    }

    fn outdoors(&self, front: &Front) -> bool {
        let size = front.rect.max - front.rect.min;
        let sky = |from: Vec3| {
            let hit = self.picker.hit((from, Vec3::Z), SKY);
            hit.is_some_and(|hit| {
                let sides = self.world.brush_side_materials.get(hit.brush);
                sides.is_some_and(|s| s.iter().any(|m| hl2_map_edit::sky::is_sky(m)))
            })
        };
        let open = [0.2, 0.5, 0.8].into_iter().filter(|part| {
            let at = front.rect.min + size * Vec2::new(*part, 0.5);
            let mut from = FRONT
                .iter()
                .map(|out| front.basis.world(at, front.out + out));
            from.any(sky)
        });
        open.count() >= 2
    }

    /// An eye that sees the wall's middle, no farther than what stands before it.
    fn view(&self, front: &Front) -> [f32; 5] {
        let size = front.rect.max - front.rect.min;
        let middle = front
            .basis
            .world((front.rect.min + front.rect.max) / 2., front.out);
        let wish = (1.25 * (size.y * 0.87).max(size.x * 0.49)).clamp(48., 1024.);
        let from = middle + front.basis.out * 2.;
        let hit = self.picker.hit((from, front.basis.out), wish);
        let away = hit.map_or(wish, |hit| (hit.distance - 16.).max(16.));
        let eye = from + front.basis.out * away;
        let yaw = (front.basis.degrees() + 180.).rem_euclid(360.);
        [eye.x.round(), eye.y.round(), eye.z.round(), fine(yaw), 0.]
    }

    /// The doors, windows and gaps on a facade, and the parts of it behind something else.
    fn openings(&self, front: &Front, face: &Face, space: &Space) -> (Vec<Found>, Vec<Found>) {
        let faces: Vec<Rect> = { front.parts.iter() }
            .flat_map(|w| &w.faces)
            .map(|f| Rect {
                min: f.rect.min.max(front.rect.min),
                max: f.rect.max.min(front.rect.max),
            })
            .filter(|f| f.min.cmplt(f.max).all())
            .collect();
        let gaps = match front.profile.is_empty() {
            true => built::gaps(front.rect, &faces, face, space),
            // A bent wall's faces lie in other planes.
            false => Vec::new(),
        };
        let corner = front.rect.min;
        let drawn = front.windows.iter().map(|w| Found {
            arched: w.arched,
            certain: !w.cut,
            ..Found::new(
                "window",
                w.rect,
                corner,
                "glass drawn in the texture".into(),
            )
        });
        let built = self.things.iter().filter_map(|t| t.on(front));
        let (covered, open): (Vec<_>, Vec<_>) = gaps.into_iter().partition(|g| g.what == "covered");
        let size = front.rect.max - front.rect.min;
        let found = built.chain(drawn).chain(open);
        let mut openings = built::once(found.filter_map(|f| f.within(size)).collect());
        in_order(&mut openings);
        for f in &mut openings {
            f.open = space.walled(face, &f.places()).is_none();
        }
        (openings, covered)
    }

    fn facade(&self, front: &Front) -> (Facade, bool) {
        let Front {
            basis, out, rect, ..
        } = front;
        let size = rect.max - rect.min;
        let face = Face {
            corner: basis.world(rect.min, *out),
            right: basis.right,
            inward: -basis.out,
            size,
            profile: front.profile.clone(),
        };
        let space = self.used.behind(&face).past_the_sky();
        let (openings, covered) = self.openings(front, &face, &space);
        let storeys = storeys::of(front, &face, &space, (&openings, &covered));
        let fits = storeys.iter().any(|s| s.room.is_some());
        let doors = storeys.iter().filter_map(|s| {
            let y = s.z[0] - rect.min.y;
            Some(storeys::door_places(s.door?, y))
        });
        let cut = openings.iter().map(Found::places).chain(doors);
        let beveled = cut
            .into_iter()
            .any(|at| space.walled(&face, &at) == Some(false));
        let materials: BTreeSet<&str> = { front.parts.iter() }
            .flat_map(|w| w.faces.iter().map(|f| walls::plain(f.material)))
            .collect();
        let unsure = |m: &&str| self.pictures.get(*m).is_some_and(|p| p.unsure);
        let unsure = materials.into_iter().filter(unsure);
        let degrees = basis.degrees();
        let facade = Facade {
            facade_id: facade_id(degrees, face.corner),
            corner: face.corner.to_array(),
            facing: degrees,
            width: fine(size.x),
            height: fine(size.y),
            profile: { front.profile.iter() }.map(|p| p.map(fine)).collect(),
            walk: self.walk(front).min(99999.).round(),
            view: self.view(front),
            beveled,
            covered: { covered.iter() }
                .map(|g| [g.x, g.y, g.width, g.height])
                .collect(),
            unsure: unsure.map(str::to_owned).collect(),
            storeys,
            openings,
            notes: Vec::new(),
        };
        (facade, fits)
    }

    /// The ground in front of a wall at `x`, close to it and beyond a cornice.
    fn ground(&self, front: &Front, x: f32) -> f32 {
        let grounds = [8., 40.].into_iter().filter_map(|out| {
            let at = Vec2::new(x, front.rect.max.y - 1.);
            let from = front.basis.world(at, front.out + out);
            crate::behind::ground(self.world, &self.picker, from)
        });
        // Rays stop a little above what they meet.
        (grounds.fold(f32::INFINITY, f32::min) * 8.).floor() / 8.
    }

    /// The front with its foot on the ground, and the windows that are above it.
    fn grounded(&self, mut front: Front<'a>) -> Front<'a> {
        let Rect { min, max } = front.rect;
        let places = [0.1, 0.5, 0.9].map(|part| min.x + (max.x - min.x) * part);
        let grounds = places.map(|x| self.ground(&front, x));
        let mut foot = grounds.into_iter().fold(f32::INFINITY, f32::min);
        // The ground may be lower at a window: a yard, an area.
        for window in &front.windows {
            if window.rect.min.y < foot {
                let own = self.ground(&front, (window.rect.min.x + window.rect.max.x) / 2.);
                if own < window.rect.max.y {
                    foot = foot.min(own);
                }
            }
        }
        if foot.is_finite() && foot < max.y - walls::LEAST.y {
            front.rect.min.y = min.y.max(foot);
        }
        let foot = front.rect.min.y;
        front.windows.retain(|w| w.rect.max.y > foot);
        for window in &mut front.windows {
            window.cut |= window.rect.min.y < foot;
            window.rect.min.y = window.rect.min.y.max(foot);
        }
        front
    }
}

fn whole(mut windows: Vec<drawn::Window>) -> Vec<drawn::Window> {
    windows.retain(drawn::Window::is_whole);
    windows
}

/// The facades of a run of narrow walls: one around each window, else one for the whole.
fn bent<'a>(site: &Site, curve: &[Wall<'a>]) -> Vec<Front<'a>> {
    // Each window as the pieces its walls show: (wall, window).
    let mut windows: Vec<Vec<(usize, drawn::Window)>> = Vec::new();
    for (i, wall) in curve.iter().enumerate() {
        for window in site.windows(wall) {
            let goes_on = |pieces: &&mut Vec<(usize, drawn::Window)>| {
                let (before, last) = pieces[pieces.len() - 1];
                before + 1 == i
                    && curve[before].rect.max.x - last.rect.max.x < 6.
                    && window.rect.min.x - wall.rect.min.x < 6.
                    && (last.rect.min.y - window.rect.min.y).abs() < 6.
            };
            match windows.iter_mut().find(goes_on) {
                Some(pieces) => pieces.push((i, window)),
                None => windows.push(vec![(i, window)]),
            }
        }
    }
    let middle = |pieces: &[(usize, drawn::Window)]| {
        let widest = pieces.iter().max_by(|a, b| {
            let width = |p: &(usize, drawn::Window)| p.1.rect.max.x - p.1.rect.min.x;
            width(a).total_cmp(&width(b))
        });
        widest.map_or(curve.len() / 2, |p| p.0)
    };
    let mut at: BTreeSet<usize> = windows.iter().map(|w| middle(w)).collect();
    if at.is_empty() {
        at.insert(curve.len() / 2);
    }
    let fronts = at.into_iter().filter_map(|i| {
        let basis = curve[i].basis;
        let (out, rect, profile) = walls::profile(curve, basis)?;
        let own = windows.iter().filter(|w| middle(w) == i);
        let seen = own.map(|pieces| {
            let ends = pieces.iter().flat_map(|(wall, w)| {
                let wall = &curve[*wall];
                [w.rect.min, w.rect.max].map(|p| basis.place(wall.basis.world(p, wall.out)).0)
            });
            let (min, max) = ends.fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(a, b), p| {
                (a.min(p), b.max(p))
            });
            drawn::Window {
                rect: Rect { min, max },
                arched: pieces.iter().any(|(_, w)| w.arched),
                cut: false,
                floor: pieces[0].1.floor,
            }
        });
        Some(Front {
            basis,
            out,
            rect,
            profile,
            look: curve[i].look.clone(),
            windows: whole(seen.collect()),
            parts: curve.to_vec(),
        })
    });
    fronts.collect()
}

/// Every wall of the map worth a facade.
fn fronts<'a>(site: &mut Site<'a>, planes: &[walls::Plane<'a>]) -> Vec<Front<'a>> {
    let all: Vec<Wall> = planes.iter().flat_map(walls::walls).collect();
    site.things.extend(built::patches(planes));
    let (curves, flat) = walls::curves(all);
    let mut out: Vec<Front> = curves.iter().flat_map(|c| bent(site, c)).collect();
    let large = flat
        .into_iter()
        .filter(|w| w.size().cmpge(walls::LEAST).all());
    out.extend(large.map(|wall| Front {
        basis: wall.basis,
        out: wall.out,
        rect: wall.rect,
        profile: Vec::new(),
        look: wall.look.clone(),
        windows: whole(site.windows(&wall)),
        parts: vec![wall],
    }));
    let grounded = out.into_iter().map(|front| site.grounded(front));
    grounded
        .filter(|f| (f.rect.max - f.rect.min).cmpge(walls::LEAST).all())
        .collect()
}

/// Facades that are kept, with what their building is known by.
struct Told {
    facade: Facade,
    look: String,
    outdoors: bool,
    /// Its lower corners, left and right.
    ends: [Vec3; 2],
}

/// What a facade is known by: the way it faces and where its corner is.
pub(crate) fn facade_id(degrees: f32, corner: Vec3) -> String {
    let side = ["east", "north", "west", "south"][(degrees / 90.).round() as usize % 4];
    let [x, y, z] = corner.to_array().map(|v| v.round() as i32);
    format!("{side}_{x}_{y}_{z}")
}

/// The part of a direction that a building's pose has to say.
fn pose_of(facing: f32) -> f32 {
    let turn = facing.rem_euclid(90.);
    if !(0.02..=89.98).contains(&turn) {
        0.
    } else {
        (turn * 1000.).round() / 1000.
    }
}

/// Makes one building of facades that touch, in its own coordinates.
fn building(mut told: Vec<Told>) -> Building {
    told.sort_by(|a, b| a.facade.facade_id.cmp(&b.facade.facade_id));
    let turn = pose_of(told[0].facade.facing);
    let [x, y, _] = told[0].facade.corner.map(|v| v.round());
    let local = |[px, py]: [f32; 2]| {
        if turn == 0. {
            return [px, py].map(fine);
        }
        let at = Vec2::from_angle(-turn.to_radians()).rotate(Vec2::new(px - x, py - y));
        [at.x, at.y].map(fine)
    };
    let (look, outdoors) = (told[0].look.clone(), told[0].outdoors);
    let facades: Vec<Facade> = { told.into_iter() }
        .map(|t| {
            let mut facade = t.facade;
            let [cx, cy, z] = facade.corner;
            let [lx, ly] = local([cx, cy]);
            facade.corner = [lx, ly, fine(z)];
            facade.facing = ((facade.facing - turn) / 90.).round().rem_euclid(4.) * 90.;
            for storey in &mut facade.storeys {
                storey.room = storey.room.map(|room| {
                    let (a, b) = (local(room.min), local(room.max));
                    Room {
                        min: [a[0].min(b[0]), a[1].min(b[1])],
                        max: [a[0].max(b[0]), a[1].max(b[1])],
                        ..room
                    }
                });
            }
            facade
        })
        .collect();
    Building {
        building_id: format!("b_{}", facades[0].facade_id),
        pose: (turn != 0.).then_some([x, y, turn]),
        look,
        outdoors,
        facades,
    }
}

/// Reads the buildings off a map as it is installed.
pub fn survey(world: &World, looks: &dyn Looks) -> Survey {
    let planes = walls::planes(world);
    let mut site = Site::of(world, looks, &planes);
    let fronts = fronts(&mut site, &planes);
    let mut skipped = 0;
    let mut told: Vec<Told> = Vec::new();
    for front in &fronts {
        let far = !site.walks.is_empty() && site.walk(front) > SCENERY;
        let (facade, fits) = site.facade(front);
        if far || (!fits && facade.openings.is_empty()) {
            skipped += 1;
            continue;
        }
        let right = Vec2::new(front.rect.max.x, front.rect.min.y);
        told.push(Told {
            facade,
            look: front.look.clone(),
            outdoors: site.outdoors(front),
            ends: [front.rect.min, right].map(|at| front.basis.world(at, front.out).with_z(0.)),
        });
    }
    // Of walls in one place, such as two faces with a hair between them, the largest.
    let area = |t: &Told| t.facade.width * t.facade.height;
    told.sort_by(|a, b| {
        let ids = a.facade.facade_id.cmp(&b.facade.facade_id);
        ids.then(area(b).total_cmp(&area(a)))
    });
    let all = told.len();
    told.dedup_by(|b, a| a.facade.facade_id == b.facade.facade_id);
    skipped += all - told.len();
    let touch = |a: usize, b: usize| {
        let (a, b) = (&told[a], &told[b]);
        a.look == b.look
            && a.outdoors == b.outdoors
            && a.facade.profile.is_empty()
            && b.facade.profile.is_empty()
            && pose_of(a.facade.facing) == pose_of(b.facade.facing)
            && a.ends
                .iter()
                .any(|p| b.ends.iter().any(|q| p.distance(*q) < 2.))
    };
    let groups = walls::groups(told.len(), touch);
    let mut left: Vec<Option<Told>> = told.into_iter().map(Some).collect();
    let mut buildings: Vec<Building> = { groups.into_iter() }
        .map(|g| building(g.into_iter().filter_map(|i| left[i].take()).collect()))
        .collect();
    buildings.sort_by(|a, b| a.building_id.cmp(&b.building_id));
    let mut notes = Vec::new();
    if world.lighting.is_none() {
        notes.push("the map does not say where its open space is: only the sky counts".into());
    }
    Survey {
        map: world.name.clone(),
        version: VERSION,
        notes,
        skipped,
        buildings,
        ..Default::default()
    }
}
