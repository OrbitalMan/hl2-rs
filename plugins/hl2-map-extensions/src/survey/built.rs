//! Doors, windows and ways through that are built: entities, props, faces with a door's or a
//! window's material, and gaps in a wall.

use super::walls::{Plane, groups, joined, look, near, overlap, plain};
use super::{Found, Front, Looks};
use crate::behind::{Face, Space};
use crate::geometry::{Rect, rect_minus};
use glam::{EulerRot, Mat3, Vec2, Vec3};
use modkit_core::World;
use std::collections::BTreeMap;

/// How far in front of a wall's plane and behind it a door of that wall stands.
const BEFORE: f32 = 24.;
const BEHIND: f32 = 40.;
/// The thickest door.
const THICK: f32 = 24.;
/// The smallest door or window, and the smallest and largest door.
const LEAST: Vec2 = Vec2::new(20., 24.);
const DOOR: [Vec2; 2] = [Vec2::new(28., 72.), Vec2::new(140., 150.)];
/// The largest patch that is one window for certain by its material's name.
const WINDOW: Vec2 = Vec2::new(160., 160.);
/// The smallest gap that is told.
const GAP: f32 = 8.;

/// Something that may be a door or a window, wherever it stands.
pub(super) struct Thing {
    what: &'static str,
    from: String,
    /// Its kind is known and not guessed by its size.
    certain: bool,
    /// The look of a patch of wall.
    look: String,
    corners: Vec<Vec3>,
}

/// `door` or `window`, if a name says so.
fn kind(name: &str) -> Option<&'static str> {
    let name = name.replace("indoor", "").replace("outdoor", "");
    let file = name.rsplit('/').next().unwrap_or_default();
    let part = ["frame", "trim", "handle", "knob", "template"];
    if part.iter().any(|p| file.contains(p)) {
        return None;
    }
    match (file.contains("door"), file.contains("window")) {
        (true, _) => Some("door"),
        (_, true) => Some("window"),
        _ => name.starts_with("glass/").then_some("window"),
    }
}

fn corners(min: Vec3, max: Vec3, place: impl Fn(Vec3) -> Vec3) -> Vec<Vec3> {
    let pick = |i: usize, axis: usize| {
        if i >> axis & 1 == 0 {
            min[axis]
        } else {
            max[axis]
        }
    };
    { 0..8 }
        .map(|i| place(Vec3::new(pick(i, 0), pick(i, 1), pick(i, 2))))
        .collect()
}

fn turned(angles: Vec3) -> Mat3 {
    let [pitch, yaw, roll] = angles.to_array().map(f32::to_radians);
    Mat3::from_euler(EulerRot::ZYX, yaw, pitch, roll)
}

/// The doors and windows among a map's entities and props.
pub(super) fn things(world: &World, looks: &dyn Looks) -> Vec<Thing> {
    let mut out = Vec::new();
    for entity in &world.entities {
        let class = entity.class();
        let model = entity.get("model").unwrap_or_default();
        let brushes = { model.strip_prefix('*') }.and_then(|id| id.parse::<usize>().ok());
        let brushes = brushes.and_then(|id| world.brush_models.iter().find(|m| m.id == id));
        let glass = || {
            let mut surfaces = brushes.into_iter().flat_map(|m| &m.surfaces);
            surfaces.any(|s| plain(&s.material).contains("glass"))
        };
        let what = match class {
            "prop_door_rotating" | "func_door" | "func_door_rotating" => "door",
            "func_breakable" | "func_breakable_surf" | "func_brush" if glass() => "window",
            _ => continue,
        };
        let origin = entity.origin();
        let corners = match brushes {
            // Its box is along the map's axes, and the door may not be.
            Some(m) => { m.surfaces.iter() }
                .flat_map(|s| s.vertices.iter().map(|v| v.position + origin))
                .collect(),
            None => {
                let angles = entity.get("angles").and_then(modkit_core::parse_vec3);
                let turn = turned(angles.unwrap_or_default());
                let Some((min, max)) = looks.model(model) else {
                    continue;
                };
                corners(min, max, |p| turn * p + origin)
            }
        };
        let id = entity.get("hammerid").map(|id| format!(", hammerid {id}"));
        out.push(Thing {
            what,
            from: format!("{class}{}", id.unwrap_or_default()),
            certain: true,
            look: String::new(),
            corners,
        });
    }
    for prop in world.model_instances.iter().filter(|p| !p.background) {
        let Some(what) = kind(prop.model.trim_end_matches(".mdl")) else {
            continue;
        };
        let Some((min, max)) = looks.model(&prop.model).filter(|_| prop.entity.is_none()) else {
            continue;
        };
        let turn = turned(prop.angles);
        out.push(Thing {
            what,
            from: format!("prop {}", prop.model),
            certain: true,
            look: String::new(),
            corners: corners(min, max, |p| turn * (p * prop.scale) + prop.origin),
        });
    }
    out
}

/// The patches of one material on a map's walls that are a door or a window by its name, or as big
/// as a door.
pub(super) fn patches(planes: &[Plane]) -> Vec<Thing> {
    let mut out = Vec::new();
    for plane in planes {
        let mut by_material: BTreeMap<&str, Vec<Rect>> = BTreeMap::new();
        for face in &plane.faces {
            let own = by_material.entry(plain(face.material)).or_default();
            own.push(face.rect);
        }
        for (material, rects) in by_material {
            for group in groups(rects.len(), |a, b| near(rects[a], rects[b], 0.6)) {
                let rect = group.into_iter().map(|i| rects[i]).reduce(joined);
                out.extend(rect.and_then(|rect| patch(plane, material, rect)));
            }
        }
    }
    out
}

fn patch(plane: &Plane, material: &str, rect: Rect) -> Option<Thing> {
    let size = rect.max - rect.min;
    let door = size.cmpge(DOOR[0]).all() && size.cmple(DOOR[1]).all();
    let (what, from, certain) = match kind(material) {
        Some("door") if !door => return None,
        // A band of wall with "window" in its name has many of them, or none.
        Some(what) => {
            let one = size.cmple(WINDOW).all() || material.starts_with("glass/");
            (what, format!("faces of {material}"), one)
        }
        None if door => {
            let from = format!("a patch of {material} as big as a door");
            ("door", from, false)
        }
        None => return None,
    };
    let Rect { min, max } = rect;
    let at = [min, max, Vec2::new(min.x, max.y), Vec2::new(max.x, min.y)];
    Some(Thing {
        what,
        from,
        certain,
        look: look(material),
        corners: at.map(|at| plane.basis.world(at, plane.out)).to_vec(),
    })
}

impl Thing {
    /// Where it is on a wall, from the wall's corner; `None` if it is no part of it.
    pub fn on(&self, front: &Front) -> Option<Found> {
        let Front {
            basis,
            out,
            rect: wall,
            look,
            ..
        } = front;
        let placed = self.corners.iter().map(|p| basis.place(*p));
        let (mut rect, mut depth) = (
            Rect {
                min: Vec2::INFINITY,
                max: Vec2::NEG_INFINITY,
            },
            [f32::INFINITY, f32::NEG_INFINITY],
        );
        if self.corners.is_empty() {
            return None;
        }
        for (at, d) in placed {
            (rect.min, rect.max) = (rect.min.min(at), rect.max.max(at));
            depth = [depth[0].min(d - out), depth[1].max(d - out)];
        }
        let middle = (rect.min + rect.max) / 2.;
        let stands = depth[1] - depth[0] <= THICK
            && (-BEHIND..=BEFORE).contains(&((depth[0] + depth[1]) / 2.))
            && middle.cmpge(wall.min).all()
            && middle.cmple(wall.max).all()
            && (rect.max - rect.min).cmpge(LEAST).all();
        // A patch that looks as the wall does is the wall, and what lies behind it another one.
        let own = !self.certain && (self.look == *look || depth[0] < -1.);
        // A door by its size alone stands on the ground.
        let floor = self.certain || self.what == "window" || rect.min.y - wall.min.y < GAP;
        (stands && !own && floor).then(|| Found {
            certain: self.certain,
            ..Found::new(self.what, rect, wall.min, self.from.clone())
        })
    }
}

/// The gaps in a wall: ways through and recesses, and the places something in front of the wall
/// covers.
pub(super) fn gaps(rect: Rect, faces: &[Rect], face: &Face, space: &Space) -> Vec<Found> {
    let mut gaps: Vec<Rect> = Vec::new();
    for gap in rect_minus(rect, faces) {
        // Columns of one gap.
        let same = |g: &&mut Rect| {
            (g.max.x - gap.min.x).abs() < 0.5
                && (g.min.y - gap.min.y).abs() < 0.5
                && (g.max.y - gap.max.y).abs() < 0.5
        };
        match gaps.iter_mut().find(same) {
            Some(before) => before.max.x = gap.max.x,
            None => gaps.push(gap),
        }
    }
    let large = |g: &Rect| (g.max - g.min).min_element() >= GAP;
    let told = gaps.into_iter().filter(large).map(|gap| {
        let middle = (gap.min + gap.max) / 2. - rect.min;
        let open = |depth: f32| space.used(face.inside(middle, depth)).is_some();
        let what = match (open(2.), open(BEHIND)) {
            (true, true) => "way through",
            (true, false) => "recess",
            _ => "covered",
        };
        Found::new(what, gap, rect.min, "a gap in the wall's faces".into())
    });
    told.collect()
}

/// `found` without what was found twice; the first stays.
pub(super) fn once(found: Vec<Found>) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for f in found {
        let same = |g: &Found| {
            let x = overlap([f.x, f.x + f.width], [g.x, g.x + g.width]);
            let y = overlap([f.y, f.y + f.height], [g.y, g.y + g.height]);
            let least = (f.width * f.height).min(g.width * g.height);
            x > 0. && y > 0. && x * y > 0.6 * least && g.what != "covered"
        };
        if !out.iter().any(same) {
            out.push(f);
        }
    }
    out
}
