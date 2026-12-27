//! The places of interest NPCs are drawn to: every hint entity, seats among them, and the marks
//! that scripted sequences send them to.

use super::{Ink, Label, Movement, NODE_RANGE, PARTS, Scene, faded};
use crate::geometry::Camera;
use glam::Vec3;
use modkit_core::{Entity, World, parse_vec3};

/// The middle of a mark over the floor, and half its size.
const LIFT: f32 = 16.;
const HALF: f32 = 6.;
/// How far its pointer goes the way an NPC faces there.
const FACING: f32 = 20.;
/// Farther ones have no name.
const NAMED: f32 = 384.;

pub(super) struct Place {
    at: Vec3,
    yaw: f32,
    name: String,
    seen: bool,
}

/// The hints and marks of a map; those at one spot share a mark.
pub(super) fn of(world: &World) -> Vec<Place> {
    let mut places: Vec<Place> = Vec::new();
    for e in world.entities.iter().filter(|e| is_hint(e) || is_mark(e)) {
        let Some(origin) = e.get("origin").and_then(parse_vec3) else {
            continue;
        };
        let at = origin + Vec3::Z * LIFT;
        if let Some(there) = places.iter_mut().find(|p| p.at.distance(at) < 1.) {
            there.name = format!("{}, {}", there.name, name(e));
            continue;
        }
        places.push(Place {
            at,
            yaw: e.get("angles").and_then(parse_vec3).map_or(0., |a| a.y),
            name: name(e),
            seen: false,
        });
    }
    places
}

fn is_hint(e: &Entity) -> bool {
    e.class().starts_with("info_") && e.class().ends_with("hint")
}

/// A sequence that is played where it stands, not where its NPC happens to be.
fn is_mark(e: &Entity) -> bool {
    let moves = e.get("m_fMoveTo").is_some_and(|v| v.trim() != "0");
    e.class() == "scripted_sequence" && moves
}

/// Its own name, and what is done there or else the kind of hint.
fn name(e: &Entity) -> String {
    let set = |key| e.get(key).map(str::trim).filter(|v| !v.is_empty());
    let kind = match set("hintactivity").or(set("m_iszPlay")) {
        Some(activity) => activity.to_owned(),
        None if is_mark(e) => "scripted".to_owned(),
        None => format!("hint {}", set("hinttype").unwrap_or("0")),
    };
    match set("targetname") {
        Some(name) => format!("{name} {kind}"),
        None => kind,
    }
}

impl Movement {
    /// An upright diamond for each, with a pointer the way an NPC faces there.
    pub(super) fn places(&mut self, scene: &Scene, camera: &Camera, first: bool) {
        let mut places = std::mem::take(&mut self.places);
        for (n, place) in places.iter_mut().enumerate() {
            let at = place.at;
            let distance = at.distance(camera.origin);
            if distance > NODE_RANGE {
                place.seen = false;
                continue;
            }
            if first || n % PARTS == self.tick % PARTS {
                place.seen = (scene.clear)(camera.origin, at);
            }
            if !place.seen {
                continue;
            }
            let alpha = faded(distance);
            let (sin, cos) = place.yaw.to_radians().sin_cos();
            let (ahead, side) = (Vec3::new(cos, sin, 0.), Vec3::new(-sin, cos, 0.));
            let corners = [Vec3::Z, side, -Vec3::Z, -side].map(|way| at + way * HALF);
            for i in 0..4 {
                self.line(
                    camera,
                    [corners[i], corners[(i + 1) % 4]],
                    Ink::Place,
                    alpha,
                );
            }
            self.line(camera, [at, at + ahead * FACING], Ink::Place, alpha);
            let ahead = (at - camera.origin).dot(camera.forward) > 1.;
            if let Some(at) = camera
                .project(corners[0])
                .filter(|_| ahead && distance < NAMED)
            {
                let text = place.name.clone();
                let ink = Ink::Place;
                self.labels.push(Label { at, text, ink });
            }
        }
        self.places = places;
    }
}
