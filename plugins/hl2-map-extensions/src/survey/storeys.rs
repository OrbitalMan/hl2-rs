//! The storeys of a wall, by its doors and windows, and the largest room that fits behind each.

use super::{Found, Front, Room, Storey, Stretch, fine};
use crate::behind::{Face, STOREY, Space};
use crate::layout::FACADE_THICKNESS;
use glam::Vec2;

/// Left around a new room.
const WALL: f32 = 8.;
/// The smallest side of a room.
const ROOM: f32 = 64.;
/// From one floor to the next at least.
const LOW: f32 = 88.;
/// A new door, with the wall above it, and what is left beside an opening.
pub(super) const DOOR: Vec2 = Vec2::new(48., 112.);
pub(super) const SIDE: f32 = 4.;
/// From a floor up to a window that says nothing else.
const SILL: f32 = 36.;

/// A floor up a wall, and what says so.
type Floor = (f32, &'static str);

/// The floors of a wall `height` high. `seams` are the lower edges of the pictures of its
/// windows, each with the lower edge of the glass.
fn floors(height: f32, found: &[Found], seams: &[(f32, Option<f32>)]) -> Vec<Floor> {
    let doors = found.iter().filter(|f| f.certain && f.what == "door");
    let doors = doors.filter(|f| f.height >= 72.).map(|f| (f.y, "door"));
    let windows = seams.iter().map(|(glass, seam)| match seam {
        Some(seam) if (0. ..=64.).contains(&(glass - seam)) => (*seam, "picture"),
        _ => ((glass - SILL).max(0.), "guess, by a window"),
    });
    let mut out: Vec<Floor> = Vec::new();
    for (y, from) in doors.chain(windows).chain([(0., "ground")]) {
        let y = if y < WALL { 0. } else { y };
        let clear = out.iter().all(|(other, _)| (y - other).abs() >= LOW);
        if clear && height - y >= LOW {
            out.push((y, from));
        }
    }
    if out.len() == 1 && out[0].1 == "ground" {
        let more = (1..).map(|n| n as f32 * (STOREY + WALL));
        out.extend({ more.take_while(|y| height - y >= STOREY) }.map(|y| (y, "guess")));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Where the storey on each floor ends: under the next one's slab, or a storey up.
fn ceiling(floors: &[Floor], i: usize, height: f32) -> f32 {
    let next = floors.get(i + 1).map_or(height, |f| f.0);
    next.min(floors[i].0 + STOREY + WALL) - WALL
}

/// The space behind a storey, and the largest room in it as (distance right, depth) corners.
fn behind(
    space: &Space,
    face: &Face,
    (floor, wall): (f32, f32),
) -> (Vec<Stretch>, Option<[Vec2; 2]>) {
    let runs = space.runs(face, floor);
    let mut best: Option<[Vec2; 2]> = None;
    let area = |[a, b]: [Vec2; 2]| (b - a).element_product();
    // A room may go on behind a stretch that is deeper.
    for (i, run) in runs.iter().enumerate() {
        let deep = |r: &&crate::behind::Run| r.behind.depth >= run.behind.depth;
        let left = runs[..i].iter().rev().take_while(deep).last();
        let right = runs[i..].iter().take_while(deep).last();
        let from = left.unwrap_or(run).x + WALL;
        let to = right.unwrap_or(run).to - WALL;
        let room = [
            Vec2::new(from, wall),
            Vec2::new(to, run.behind.depth - WALL),
        ];
        let fits = (room[1] - room[0]).min_element() >= ROOM;
        if fits && best.is_none_or(|b| area(room) > area(b)) {
            best = Some(room);
        }
    }
    let told = runs.into_iter().map(|run| Stretch {
        x: run.x,
        to: run.to,
        depth: run.behind.depth,
        then: run.behind.what.to_owned(),
    });
    (told.collect(), best)
}

/// Places all over a new door.
pub(super) fn door_places(x: f32, y: f32) -> Vec<Vec2> {
    let across = [1., DOOR.x / 2., DOOR.x - 1.];
    let places = across
        .iter()
        .flat_map(|dx| [4., DOOR.y / 2., DOOR.y - 8.].map(|dy| (dx, dy)));
    { places }
        .map(|(dx, dy)| Vec2::new(x + dx, y + dy))
        .collect()
}

/// Where a new door fits between `from` and `to` in a storey, as near to the middle as the rest
/// of the wall lets it.
fn door_at(
    (face, space): (&Face, &Space),
    [from, to]: [f32; 2],
    y: f32,
    on: &[&Found],
) -> Option<f32> {
    let clear = |x: f32| {
        let beside = |f: &&Found| {
            f.x - SIDE >= x + DOOR.x
                || f.x + f.width + SIDE <= x
                || f.y >= y + DOOR.y
                || f.y + f.height <= y
        };
        x >= from + SIDE
            && x + DOOR.x <= to - SIDE
            && on.iter().all(beside)
            && door_places(x, y)
                .into_iter()
                .all(|at| space.walled(face, &[at]).is_some())
    };
    let middle = ((from + to - DOOR.x) / 2.).round();
    let steps = (0..64).map(|n| n as f32 * 8.);
    { steps.flat_map(|off| [middle + off, middle - off]) }.find(|x| clear(*x))
}

/// The storeys of a facade with its openings.
pub(super) fn of(
    front: &Front,
    face: &Face,
    space: &Space,
    (openings, covered): (&[Found], &[Found]),
) -> Vec<Storey> {
    let (foot, height) = (front.rect.min.y, face.size.y);
    let seams: Vec<(f32, Option<f32>)> = { front.windows.iter() }
        .map(|w| (w.rect.min.y - foot, w.floor.map(|y| y - foot)))
        .collect();
    let deepest = front.profile.iter().map(|p| p[1]).fold(0., f32::max);
    let floors = floors(height, openings, &seams);
    let storeys = floors.iter().enumerate().map(|(i, (y, from))| {
        let ceiling = ceiling(&floors, i, height);
        let (behind, room) = behind(space, face, (*y, FACADE_THICKNESS + deepest));
        let high = ceiling - y >= DOOR.y && front.profile.is_empty();
        let on: Vec<&Found> = openings.iter().chain(covered).collect();
        let door = room.filter(|_| high);
        let door = door.and_then(|[a, b]| door_at((face, space), [a.x, b.x], *y, &on));
        let room = room.map(|corners| {
            let [a, b] = corners.map(|p| face.inside(Vec2::new(p.x, *y), p.y));
            Room {
                min: [a.x, a.y],
                max: [b.x, b.y],
                sky: space.sky_between(a, b.with_z(b.z + ceiling - y)),
            }
        });
        Storey {
            z: [fine(foot + y), fine(foot + ceiling)],
            from: (*from).to_owned(),
            behind,
            door,
            room,
        }
    });
    storeys.collect()
}
