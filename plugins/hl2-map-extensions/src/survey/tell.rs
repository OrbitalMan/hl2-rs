//! A survey in words: one facade in full, with a building for a map file, and its neighbours in a
//! line each.

use super::storeys::{DOOR, SIDE};
use super::{Building, Facade, Found, Storey, Survey};
use crate::geometry::Aabb;
use glam::{Vec2, Vec3};
use hl2_map_edit::command::tenth;
use modkit_core::World;
use std::collections::BTreeMap;

/// Facades told in a line each.
const LISTED: usize = 6;
/// Stretches of the space behind a storey that are told.
const STRETCHES: usize = 5;
/// The largest side of a room written out.
const ROOM: f32 = 256.;

/// Told where nobody says what map files build.
const AS_INSTALLED: &str = "  free space is the map's as installed: rooms that map files build are NOT counted; look in the map file, or run map_ext template in the game";

/// A room that a map file has built on the running map.
#[derive(Clone, Debug)]
pub struct Taken {
    /// `building/storey/room`.
    path: String,
    around: Aabb,
}

/// The rooms map files have built on a map.
pub fn taken(world: &World) -> Vec<Taken> {
    let mut rooms: BTreeMap<String, Aabb> = BTreeMap::new();
    for part in &world.provenance {
        let path: Vec<&str> = part.path.split('/').take(3).collect();
        if path.len() < 3 || path[1] == "facades" {
            continue;
        }
        let brushes = world.brushes.get(part.brushes.clone()).unwrap_or_default();
        for b in brushes.iter().filter_map(Aabb::enclosing) {
            let whole = rooms.entry(path.join("/")).or_insert(b);
            *whole = whole.union(b);
        }
    }
    let rooms = rooms.into_iter();
    rooms.map(|(path, around)| Taken { path, around }).collect()
}

/// A facade as it stands in the map.
pub(crate) struct Standing {
    pub corner: Vec3,
    pub right: Vec3,
    pub out: Vec3,
}

impl Building {
    pub(crate) fn standing(&self, facade: &Facade) -> Standing {
        let [x, y, turn] = self.pose.unwrap_or_default();
        let turned = |v: Vec2| Vec2::from_angle(turn.to_radians()).rotate(v);
        let [cx, cy, z] = facade.corner;
        let corner = turned(Vec2::new(cx, cy)) + Vec2::new(x, y);
        let out = turned(Vec2::from_angle(facade.facing.to_radians()));
        Standing {
            corner: corner.extend(z),
            right: out.perp().extend(0.),
            out: out.extend(0.),
        }
    }

    /// The rooms of `taken` where a storey's room would be.
    fn meets<'a>(&self, storey: &Storey, taken: &'a [Taken]) -> Vec<&'a str> {
        let Some(room) = storey.room else {
            return Vec::new();
        };
        let [x, y, turn] = self.pose.unwrap_or_default();
        let turn = Vec2::from_angle(turn.to_radians());
        let ([ax, ay], [bx, by]) = (room.min, room.max);
        let corners = [[ax, ay], [bx, ay], [ax, by], [bx, by]];
        let corners = corners.map(|p| turn.rotate(Vec2::from(p)) + Vec2::new(x, y));
        let min = corners.into_iter().fold(Vec2::INFINITY, Vec2::min);
        let max = corners.into_iter().fold(Vec2::NEG_INFINITY, Vec2::max);
        let (min, max) = (min.extend(storey.z[0]), max.extend(storey.z[1]));
        // Walls and slabs may touch.
        let met = taken.iter().filter(|t| {
            (t.around.min + 8.).cmplt(max).all() && (t.around.max - 8.).cmpgt(min).all()
        });
        met.map(|t| t.path.as_str()).collect()
    }

    /// The distance of a point to a facade, from behind it more than from before it.
    pub(super) fn distance(&self, facade: &Facade, p: Vec3) -> f32 {
        let at = self.standing(facade);
        let from = p - at.corner;
        let on = Vec2::new(from.dot(at.right), from.z);
        let off = on - on.clamp(Vec2::ZERO, Vec2::new(facade.width, facade.height));
        let out = from.dot(at.out);
        let out = if out < -8. { 4. * out } else { out };
        off.extend(out).length()
    }
}

/// Numbers as a map file has them: `[1, 2.5]`.
fn numbers(all: &[f32]) -> String {
    let all: Vec<String> = all.iter().map(f32::to_string).collect();
    format!("[{}]", all.join(", "))
}

fn place(found: &Found) -> String {
    let [x, y, w, h] = [found.x, found.y, found.width, found.height].map(tenth);
    let likely = if found.certain {
        ""
    } else {
        " (likely, look first)"
    };
    let arched = if found.arched { "arched " } else { "" };
    let what = &found.what;
    let from = &found.from;
    let open = if found.open && matches!(what.as_str(), "door" | "window") {
        ", no wall behind it"
    } else {
        ""
    };
    let id = &found.id;
    format!("  {id}: {arched}{what}{likely} at x {x}, y {y}: {w} x {h}, {from}{open}")
}

fn storey(storey: &Storey) -> String {
    let [low, high] = storey.z.map(tenth);
    let room = match storey.room {
        Some(room) => {
            let [min, max] = [room.min, room.max].map(|p| numbers(&p.map(tenth)));
            let sky = if room.sky {
                " (partly in the solid sky)"
            } else {
                ""
            };
            format!("room up to min {min}, max {max}{sky}")
        }
        None => "no room fits".to_owned(),
    };
    let told = storey.behind.iter().take(STRETCHES).map(|s| {
        let [x, to, depth] = [s.x, s.to, s.depth].map(tenth);
        format!("x {x} to {to}: {depth} deep, then {}", s.then)
    });
    let told: Vec<String> = told.collect();
    let more = match storey.behind.len() > STRETCHES {
        true => format!("; {} more", storey.behind.len() - STRETCHES),
        false => String::new(),
    };
    let from = &storey.from;
    let behind = told.join("; ");
    format!("  storey z {low} to {high} ({from}): {room}; {behind}{more}")
}

fn line(building: &Building, facade: &Facade) -> String {
    let count = |what: &str| facade.openings.iter().filter(|f| f.what == what).count();
    let rooms = facade.storeys.iter().filter(|s| s.room.is_some()).count();
    let [w, h] = [facade.width, facade.height].map(tenth);
    let where_ = if building.outdoors {
        "outdoors"
    } else {
        "indoors"
    };
    format!(
        "{} of {} ({}, {where_}): {w} x {h}, {} windows, {} doors, room behind {rooms} of {} storeys",
        facade.facade_id,
        building.building_id,
        building.look,
        count("window"),
        count("door"),
        facade.storeys.len()
    )
}

/// An opening of a map file that takes the place of one of the template. A door may stand a little
/// in the ground: it starts at the floor, `low`.
pub(crate) fn taken_over(found: &Found, low: f32, to: &str) -> String {
    let kind = if found.what == "door" {
        "door.hinged"
    } else {
        "glass.window"
    };
    let sunk = match found.y < low {
        true => format!(
            r#""y": {low}, "height": {}, "#,
            found.y + found.height - low
        ),
        false => String::new(),
    };
    let id = &found.id;
    format!(r#"{{ "opening": "{kind}", "template": "{id}", {sunk}"to": "{to}" }}"#)
}

/// Openings of a storey as a map file has them, with the room they lead to around the first.
fn opened(facade: &Facade, storey: &Storey, id: &str) -> Option<(Vec<String>, [f32; 2])> {
    let foot = facade.corner[2];
    let [low, high] = storey.z.map(|z| z - foot);
    // Where the room is along the wall: it is as far from the corner as the free stretches say.
    let room = storey.room?;
    let along = |p: [f32; 2]| {
        let right = Vec2::from_angle(facade.facing.to_radians()).perp();
        (Vec2::from(p) - Vec2::new(facade.corner[0], facade.corner[1])).dot(right)
    };
    let (a, b) = (along(room.min), along(room.max));
    let (from, to) = (a.min(b), a.max(b));
    let fits = |f: &&Found| {
        f.certain
            && !f.open
            && matches!(f.what.as_str(), "window" | "door")
            && f.x >= from + SIDE
            && f.x + f.width <= to - SIDE
            && f.y >= low - 1.
            && f.y + f.height <= high
    };
    let found: Vec<&Found> = facade.openings.iter().filter(fits).collect();
    let door = storey.door.map_or((from + to) / 2., |x| x + DOOR.x / 2.);
    let middle = found.first().map_or(door, |f| f.x + f.width / 2.);
    let width = (to - from).min(ROOM);
    let start = (middle - width / 2.).min(to - width).max(from);
    let within = |f: &&&Found| f.x >= start + SIDE && f.x + f.width <= start + width - SIDE;
    let lines = found.iter().filter(within).map(|f| taken_over(f, low, id));
    Some((lines.collect(), [start, start + width]))
}

/// A building for a map file: the facade with its doors and windows made real, and a room behind
/// each storey where one fits.
pub(super) fn building(building: &Building, facade: &Facade) -> Vec<String> {
    let (mut openings, mut storeys) = (Vec::new(), Vec::new());
    let all = facade.storeys.iter().enumerate().filter_map(|(i, storey)| {
        let id = format!("room_{i}");
        let (lines, ends) = opened(facade, storey, &id)?;
        Some((i, storey, storey.room?, id, lines, ends))
    });
    let mut all: Vec<_> = all.collect();
    // A room nobody can look into is of no use: without any opening the lowest gets a new door.
    if all.iter().all(|(.., lines, _)| lines.is_empty())
        && let Some((_, storey, _, id, lines, _)) = all.iter_mut().find(|a| a.1.door.is_some())
        && let Some(x) = storey.door
    {
        let y = storey.z[0] - facade.corner[2];
        lines.push(format!(
            r#"{{ "opening": "door.plain", "x": {x}, "y": {y}, "to": "{id}" }}"#
        ));
    }
    all.retain(|(.., lines, _)| !lines.is_empty());
    if all.is_empty() {
        return vec!["  nothing on it can be opened as it is".into()];
    }
    for (i, storey, room, id, lines, [start, end]) in all {
        openings.extend(lines);
        let out = Vec2::from_angle(facade.facing.to_radians());
        let corner = Vec2::new(facade.corner[0], facade.corner[1]);
        let depth = |p: [f32; 2]| (corner - Vec2::from(p)).dot(out);
        let near = depth(room.min).min(depth(room.max));
        let far = depth(room.min).max(depth(room.max)).min(near + ROOM);
        let at = |x: f32, d: f32| corner + out.perp() * x - out * d;
        let (a, b) = (at(start, near), at(end, far));
        let (min, max) = (a.min(b), a.max(b));
        let show = |p: Vec2| numbers(&p.to_array().map(super::fine));
        let [low, high] = storey.z;
        storeys.push(format!(
            r#"    {{ "storey_id": "storey_{i}", "z": [{low}, {high}], "rooms": [{{ "room_id": "{id}", "min": {}, "max": {} }}] }}"#,
            show(min),
            show(max)
        ));
    }
    let pose = building.pose.or(facade.beveled.then_some([0.; 3]));
    let pose = pose.map(|p| format!(r#" "pose": {},"#, numbers(&p)));
    let (id, facade_id) = (&building.building_id, &facade.facade_id);
    let mut out = vec![
        format!(
            r#"{{ "building_id": "{}", "kit": "room.basic",{}"#,
            id,
            pose.unwrap_or_default()
        ),
        format!(r#"  "facades": [{{ "facade_id": "{facade_id}", "template": "{id}/{facade_id}","#),
        r#"    "openings": ["#.to_owned(),
    ];
    let listed = |lines: Vec<String>, indent: &str| {
        let last = lines.len().saturating_sub(1);
        let comma = move |i: usize| if i < last { "," } else { "" };
        let lines = lines.into_iter().enumerate();
        lines
            .map(|(i, l)| format!("{indent}{l}{}", comma(i)))
            .collect::<Vec<_>>()
    };
    out.extend(listed(openings, "      "));
    out.push("    ] }],".into());
    out.push(r#"  "storeys": ["#.into());
    out.extend(listed(storeys, ""));
    out.push("  ] }".into());
    out
}

impl Survey {
    pub(super) fn all(&self) -> impl Iterator<Item = (&Building, &Facade)> {
        let of = |b| move |f| (b, f);
        self.buildings
            .iter()
            .flat_map(move |b| b.facades.iter().map(of(b)))
    }

    fn head(&self, file: &str) -> String {
        let facades = self.all().count();
        format!(
            "map_ext template: {}: {} buildings, {facades} facades, in {file}",
            self.map,
            self.buildings.len()
        )
    }

    fn full(&self, (b, f): (&Building, &Facade), taken: Option<&[Taken]>) -> Vec<String> {
        let mut out = vec![line(b, f)];
        out.extend(self.notes.iter().map(|note| format!("  {note}")));
        let eye = f.view.map(|v| v.to_string()).join(",");
        out.push(format!("  look at it: map_check.py --see={eye}"));
        out.extend(f.openings.iter().map(place));
        if !f.covered.is_empty() {
            let count = f.covered.len();
            out.push(format!("  {count} of its parts behind something else"));
        }
        for material in &f.unsure {
            out.push(format!(
                "  not measured: something is drawn on {material}, look at it"
            ));
        }
        out.extend(f.notes.iter().map(|note| format!("  noted: {note}")));
        for s in &f.storeys {
            out.push(storey(s));
            let met = b.meets(s, taken.unwrap_or_default());
            if !met.is_empty() {
                out.push(format!("    a map file builds there: {}", met.join(", ")));
            }
        }
        if taken.is_none() {
            out.push(AS_INSTALLED.into());
        }
        out.extend(building(b, f));
        out
    }

    /// The facade nearest to a point in full, and others around it in a line each.
    pub fn near(&self, file: &str, point: Vec3, taken: Option<&[Taken]>) -> Vec<String> {
        let mut all: Vec<_> = self
            .all()
            .map(|(b, f)| (b.distance(f, point), b, f))
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = vec![self.head(file)];
        let Some((_, b, f)) = all.first() else {
            out.push("  no wall here can be extended".into());
            return out;
        };
        out.extend(self.full((b, f), taken));
        out.push("around it:".into());
        let others = all.iter().skip(1).take(LISTED);
        out.extend(others.map(|(d, b, f)| format!("  {} away: {}", d.round(), line(b, f))));
        out
    }

    /// The facade or building with this id.
    fn named(&self, file: &str, id: &str, taken: Option<&[Taken]>) -> Result<Vec<String>, String> {
        let mut out = vec![self.head(file)];
        if let Some((b, f)) = self.all().find(|(_, f)| f.facade_id == id) {
            out.extend(self.full((b, f), taken));
            return Ok(out);
        }
        let known = self.buildings.iter().find(|b| b.building_id == id);
        let b = known.ok_or_else(|| {
            format!(
                "map_ext template: {} has no facade or building {id}",
                self.map
            )
        })?;
        out.extend(b.facades.iter().map(|f| format!("  {}", line(b, f))));
        Ok(out)
    }

    /// What a command asks for: an id, or a place `x,y,z`.
    /// `taken` is what map files have built, where that is known.
    pub fn asked(
        &self,
        file: &str,
        what: &str,
        taken: Option<&[Taken]>,
    ) -> Result<Vec<String>, String> {
        let numbers: Vec<f32> = what
            .split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect();
        match numbers.as_slice() {
            [x, y, z] => Ok(self.near(file, Vec3::new(*x, *y, *z), taken)),
            _ => self.named(file, what, taken),
        }
    }
}

impl Survey {
    /// Every building in a line.
    pub fn outline(&self, file: &str) -> Vec<String> {
        let mut out = vec![self.head(file)];
        out.extend(self.notes.iter().map(|note| format!("  {note}")));
        out.extend(self.buildings.iter().map(|b| {
            let ids: Vec<&str> = b.facades.iter().map(|f| f.facade_id.as_str()).collect();
            let where_ = if b.outdoors { "outdoors" } else { "indoors" };
            format!(
                "  {} ({}, {where_}): {}",
                b.building_id,
                b.look,
                ids.join(", ")
            )
        }));
        out
    }
}
