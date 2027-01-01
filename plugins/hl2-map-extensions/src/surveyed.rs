//! Walls of a map file taken from the map's template (`survey`). A facade names its wall there and
//! its openings the doors and windows they take the place of, and the numbers come from that. On a
//! map that has a template this is the only way to open a wall of the map: a facade with numbers of
//! its own is refused, unless it is a wall that the file itself builds (`wall_of`, `profile_of`).

use crate::Catalog;
use crate::format::MapExtension;
use crate::geometry::Rect;
use crate::layout::{Building, Facade, WallOpening};
use crate::miniature::Space;
use crate::survey::{self, Found, Survey, fine};
use glam::{Vec2, Vec3};

/// Insets and turns below this are what rounding leaves of a flat wall.
const FLAT: f32 = 0.05;
/// How far off its room's wall a `wall_of` may stand.
const OFF: f32 = 0.5;

/// A room of the file, to tell its walls by.
struct Room {
    building: String,
    id: String,
    pose: Option<[f32; 3]>,
    min: [f32; 2],
    max: [f32; 2],
}

/// The facade's own system: where its building's has its origin and axes in the map.
#[derive(Clone, Copy)]
struct Frame {
    origin: Vec2,
    turn: Vec2,
}

impl Frame {
    fn of(pose: Option<[f32; 3]>) -> Self {
        let [x, y, turn] = pose.unwrap_or_default();
        Self {
            origin: Vec2::new(x, y),
            turn: Vec2::from_angle(turn.to_radians()),
        }
    }
    fn world(self, p: Vec2) -> Vec2 {
        self.turn.rotate(p) + self.origin
    }
    /// A direction of the map in this system.
    fn turned(self, v: Vec2) -> Vec2 {
        Vec2::new(self.turn.x, -self.turn.y).rotate(v)
    }
    fn local(self, p: Vec2) -> Vec2 {
        self.turned(p - self.origin)
    }
}

/// A wall of the template as a facade of a building sees it.
struct Seen {
    corner: [f32; 3],
    facing: f32,
    profile: Vec<[f32; 2]>,
    /// The template's own line, and where each of its places is along the facade.
    line: Vec<[f32; 2]>,
    along: Vec<f32>,
}

impl Seen {
    fn of(
        pose: Option<[f32; 3]>,
        (of, wall): (&survey::Building, &survey::Facade),
    ) -> Result<Self, String> {
        let frame = Frame::of(pose);
        let standing = of.standing(wall);
        let turned = |v: Vec3| frame.turned(v.truncate());
        let degrees = turned(standing.out).to_angle().to_degrees();
        let facing = (degrees / 90.).round() * 90.;
        let out = Vec2::from_angle(facing.to_radians()).round();
        let right = out.perp();
        let line = match wall.profile.is_empty() {
            true => vec![[0., 0.], [wall.width, 0.]],
            false => wall.profile.clone(),
        };
        let places = line.iter().map(|[x, inset]| {
            let at = standing.corner + standing.right * *x - standing.out * *inset;
            let at = frame.local(at.truncate());
            Vec2::new(at.dot(right), at.dot(out))
        });
        let places: Vec<Vec2> = places.collect();
        let ahead = places.windows(2).all(|p| p[1].x > p[0].x);
        let furthest = places.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
        let flat = places.iter().all(|p| furthest - p.y < FLAT);
        if !ahead || (wall.profile.is_empty() && !flat) {
            let pose = of.pose.unwrap_or_default();
            return Err(format!(
                "{} is turned to the building: give that the \"pose\" {pose:?}, or one turned as much",
                wall.facade_id
            ));
        }
        let start = places[0].x;
        let corner = right * start + out * furthest;
        let bends = places.iter().map(|p| [p.x - start, furthest - p.y]);
        Ok(Self {
            corner: [fine(corner.x), fine(corner.y), wall.corner[2]],
            facing: facing.rem_euclid(360.),
            profile: match flat {
                true => Vec::new(),
                false => bends.map(|p| p.map(fine)).collect(),
            },
            line,
            along: places.iter().map(|p| p.x - start).collect(),
        })
    }

    /// Where a place along the template's wall is along the facade.
    fn along(&self, x: f32) -> f32 {
        let last = self.line.len() - 2;
        let after = self.line.iter().skip(1).position(|[at, _]| *at >= x);
        let i = after.unwrap_or(last).min(last);
        let ([from, _], [to, _]) = (self.line[i], self.line[i + 1]);
        let part = (x - from) / (to - from).max(1e-3);
        self.along[i] + (self.along[i + 1] - self.along[i]) * part
    }

    fn rect(&self, found: &Found) -> Rect {
        let x = self.along(found.x);
        Rect {
            min: Vec2::new(x, found.y),
            max: Vec2::new(self.along(found.x + found.width), found.y + found.height),
        }
    }
}

impl WallOpening {
    /// Takes its place, and the size that nobody gives, from a door or window of the template.
    fn take(&mut self, found: &Found, seen: &Seen, catalog: &Catalog) -> Result<(), String> {
        if !self.x.is_nan() {
            return Err("its x comes from its template: leave it out".into());
        }
        if !found.certain {
            let id = &found.id;
            return Err(format!(
                "{id} is only likely: look at it, then `map_ext template confirm <facade> {id}`, or `add` it with its numbers"
            ));
        }
        let rect = seen.rect(found);
        let kit = catalog.window(&self.opening);
        let [side, below, above] = kit.map_or([0.; 3], |w| w.around);
        // Models keep their size.
        let own = catalog.opening(&self.opening);
        let own = own.filter(|o| !o.entities.is_empty());
        let size = rect.max - rect.min;
        if own.is_none() {
            self.width.get_or_insert(fine(size.x + 2. * side));
            self.height.get_or_insert(fine(size.y + below + above));
        }
        let width = self.width.or(own.map(|o| o.width)).unwrap_or(size.x);
        self.x = fine((rect.min.x + rect.max.x - width) / 2.);
        self.y.get_or_insert(fine(rect.min.y - below));
        Ok(())
    }

    /// Refuses one with numbers of its own where the template has a door or window for certain.
    fn clear(&self, wall: &survey::Facade, seen: &Seen, catalog: &Catalog) -> Result<(), String> {
        if self.x.is_nan() {
            return Err("it has no x, and no template to take it from".into());
        }
        let id = &self.opening;
        let window = catalog.window(id).map(|w| (w.width, w.height));
        let own = catalog.opening(id).map(|o| (Some(o.width), Some(o.height)));
        let (width, height) = window.or(own).unwrap_or_default();
        let size = [self.width.or(width), self.height.or(height)].map(Option::unwrap_or_default);
        let min = Vec2::new(self.x, self.y.unwrap_or_default());
        let max = min + Vec2::from(size);
        let met = wall.openings.iter().find(|found| {
            let known = matches!(found.what.as_str(), "door" | "window") && found.certain;
            let there = seen.rect(found);
            known && (min + 1.).cmplt(there.max).all() && (max - 1.).cmpgt(there.min).all()
        });
        match met {
            Some(found) => Err(format!(
                "the map has {} there: give \"template\": \"{}\" in place of x",
                found.id, found.id
            )),
            None => Ok(()),
        }
    }
}

impl Facade {
    fn given(&self) -> bool {
        let numbers = [self.facing, self.width, self.height];
        !self.corner.iter().chain(&numbers).any(|n| n.is_nan())
    }

    fn any_given(&self) -> bool {
        let numbers = [self.facing, self.width, self.height];
        self.corner.iter().chain(&numbers).any(|n| !n.is_nan()) || !self.profile.is_empty()
    }

    /// Takes its wall from the template.
    fn take(
        &mut self,
        id: &str,
        (survey, pose): (&Survey, Option<[f32; 3]>),
        catalog: &Catalog,
    ) -> Result<(), String> {
        if self.any_given() || self.wall_of.is_some() || self.profile_of.is_some() {
            return Err(format!(
                "its wall is {id} of the template: leave out corner, facing, width, height, profile, wall_of and profile_of"
            ));
        }
        if !id.contains('/') {
            return Err(format!("template {id}: write building_id/facade_id"));
        }
        let (of, wall) = survey.facade(id)?;
        let seen = Seen::of(pose, (of, wall))?;
        for (n, opening) in self.openings.iter_mut().enumerate() {
            let settled = match opening.template.clone() {
                Some(id) => wall
                    .opening(&id)
                    .and_then(|found| opening.take(found, &seen, catalog)),
                None => opening.clear(wall, &seen, catalog),
            };
            settled.map_err(|e| format!("openings/{n}: {e}"))?;
        }
        let width = seen.along.last().copied().unwrap_or(wall.width);
        (self.corner, self.facing) = (seen.corner, seen.facing);
        (self.width, self.height) = (fine(width), wall.height);
        self.profile = seen.profile;
        Ok(())
    }

    /// Whether it is a wall of the room it names.
    fn is_wall_of(
        &self,
        name: &str,
        (building, pose): (&str, Option<[f32; 3]>),
        rooms: &[Room],
    ) -> Result<(), String> {
        let (of, id) = name.split_once('/').unwrap_or((building, name));
        let room = rooms.iter().find(|r| r.building == of && r.id == id);
        let room = room.ok_or_else(|| format!("wall_of: the file has no room {name}"))?;
        if room.pose.unwrap_or_default() != pose.unwrap_or_default() {
            return Err(format!("wall_of: {name} has another pose"));
        }
        let axis = usize::from(self.facing.rem_euclid(180.) == 90.);
        // Seen from in there it faces into the room.
        let wall = match self.facing.rem_euclid(360.) < 135. {
            true => room.min[axis],
            false => room.max[axis],
        };
        let off = (self.corner[axis] - wall).abs();
        match off <= OFF {
            true => Ok(()),
            false => Err(format!("wall_of: that wall of {name} is {off} away")),
        }
    }

    /// Refuses a wall of the map that is not taken from its template.
    fn refuse(&self, survey: &Survey, pose: Option<[f32; 3]>) -> String {
        let out = Vec2::from_angle(self.facing.to_radians());
        let middle = Vec2::new(self.corner[0], self.corner[1]) + out.perp() * self.width / 2.;
        let frame = Frame::of(pose);
        let place = frame
            .world(middle)
            .extend(self.corner[2] + self.height / 2.);
        let known = survey.on(place, frame.turn.rotate(out).extend(0.));
        match known {
            Some((b, f)) => format!(
                "the map's template has this wall: give \"template\": \"{}/{}\" in place of its numbers",
                b.building_id, f.facade_id
            ),
            None => "walls of the map come from its template: name one with \"template\". If the template lacks it, `map_ext wall` in front of it adds it; a wall that this file builds names its room with \"wall_of\"".into(),
        }
    }
}

fn rooms(buildings: &[Building]) -> Vec<Room> {
    let of = |b: &Building| {
        let rooms = b.storeys.iter().flat_map(|s| &s.rooms);
        let rooms = rooms.map(|r| Room {
            building: b.id.clone(),
            id: r.id.clone(),
            pose: b.pose,
            min: r.min,
            max: r.max,
        });
        rooms.collect::<Vec<_>>()
    };
    buildings.iter().flat_map(of).collect()
}

/// Openings of a room's walls have numbers of their own.
fn check_rooms(building: &Building) -> Result<(), String> {
    for room in building.storeys.iter().flat_map(|s| &s.rooms) {
        for (_, key, wall) in room.walls() {
            for (n, opening) in wall.openings.iter().enumerate() {
                let wrong = match (&opening.template, opening.x.is_nan()) {
                    (Some(_), _) => "template: only a facade's openings have one",
                    (None, true) => "missing field `x`",
                    _ => continue,
                };
                let (building, room) = (&building.id, &room.id);
                return Err(format!("{building}/{room}/{key}/openings/{n}: {wrong}"));
            }
        }
    }
    Ok(())
}

impl MapExtension {
    /// Gives every facade and opening its numbers, from the map's template where it names that.
    pub(super) fn settle(&mut self, shared: &Catalog) -> Result<(), String> {
        self.buildings.iter().try_for_each(check_rooms)?;
        if self.buildings.iter().all(|b| b.facades.is_empty()) {
            return Ok(());
        }
        let survey = shared.surveys.of(&self.game, &self.map)?;
        let rooms = rooms(&self.buildings);
        let catalog = self.local.as_deref().unwrap_or(shared);
        let mut walls = Vec::new();
        for building in &mut self.buildings {
            let (id, pose) = (building.id.as_str(), building.pose);
            // What is in the sky has no walls of the map.
            let known = survey.as_deref().filter(|_| building.space == Space::Map);
            for facade in &mut building.facades {
                let error = |e: String, f: &str| format!("{id}/facades/{f}: {e}");
                let own = facade.id.clone();
                match (facade.template.clone(), known) {
                    (Some(wall), Some(survey)) => facade.take(&wall, (survey, pose), catalog),
                    (Some(_), None) => Err(format!(
                        "template: {} has none yet; `map_template {}` measures it",
                        self.map, self.map
                    )),
                    (None, _) if !facade.given() => {
                        Err("it needs a template, or a corner, facing, width and height".into())
                    }
                    (None, known) => {
                        let lacks = facade.openings.iter().any(|o| o.x.is_nan());
                        match (&facade.wall_of, known) {
                            _ if lacks => Err("an opening has no x".into()),
                            (Some(room), _) => facade.is_wall_of(room, (id, pose), &rooms),
                            (None, Some(survey)) if facade.profile_of.is_none() => {
                                Err(facade.refuse(survey, pose))
                            }
                            _ => Ok(()),
                        }
                    }
                }
                .map_err(|e| error(e, &own))?;
                walls.push(wall_of_text(facade));
            }
        }
        self.walls = walls.join("\n");
        Ok(())
    }
}

/// The numbers of a facade and its openings.
fn wall_of_text(f: &Facade) -> String {
    let openings = f.openings.iter().map(|o| (o.x, o.y, o.width, o.height));
    let openings: Vec<_> = openings.collect();
    let Facade {
        corner,
        facing,
        width,
        height,
        profile,
        ..
    } = f;
    format!("{corner:?} {facing} {width} {height} {profile:?} {openings:?}")
}
