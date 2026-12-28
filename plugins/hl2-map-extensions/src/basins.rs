//! Basins: a hole in a room's floor with walls and a bottom of its own, to be filled with water
//! (`water`), and steps down into it along one side.

use crate::Catalog;
use crate::format::Panel;
use crate::geometry::{Aabb, Facing};
use crate::plan::Building;
use crate::wall::sides::Hole;
use glam::{Vec2, Vec3};
use hl2_map_edit::brush::{self, SIDES, Sides};
use modkit_core::{Brush, Plane, World};
use serde::Deserialize;

const SOLID: u32 = 1;
/// Contents only players stop at (Source SDK `public/bspflags.h`).
const PLAYER_CLIP: u32 = 0x10000;
/// Contents only characters stop at.
const NPC_CLIP: u32 = 0x20000;
/// How high it keeps them out: over what they step up to.
const FENCE: f32 = 72.;
/// How thick its walls and its bottom are.
const SHELL: f32 = 8.;
/// The highest step a player walks up.
const STEP_UP: f32 = 18.;
/// How far from it people keep: half of one, and a little.
const CLEAR: f32 = 16.;

/// `min` and `max` are measured on the floor, from the room's min corner.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Basin {
    min: [f32; 2],
    max: [f32; 2],
    depth: f32,
    /// Of its walls, bottom and steps.
    panel: String,
    steps: Option<Steps>,
}

/// Steps along the whole of one side, from the floor down to the bottom.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Steps {
    side: Side,
    /// How high a step may be.
    #[serde(default = "rise")]
    height: f32,
    #[serde(default = "tread")]
    depth: f32,
}

const fn rise() -> f32 {
    16.
}
const fn tread() -> f32 {
    18.
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Side {
    MinX,
    MaxX,
    MinY,
    MaxY,
}

/// A basin where it is: its inside, from the bottom to the floor of its room.
#[derive(Clone, Debug)]
pub struct Placed {
    pub(crate) inside: Aabb,
    panel: String,
    steps: Vec<Aabb>,
    /// From the edge of one step to that of the next: a swimmer is not lifted over a step, and
    /// glides up this instead.
    ramp: Option<Brush>,
}

impl Basin {
    /// The basin in the floor of a room, whose footprint is given, at height `floor`.
    pub(crate) fn place(
        &self,
        (min, max): (Vec2, Vec2),
        floor: f32,
        catalog: &Catalog,
    ) -> Result<Placed, String> {
        let (low, high) = (min + Vec2::from(self.min), min + Vec2::from(self.max));
        if !low.cmplt(high).all() || !low.cmpgt(min).all() || !high.cmplt(max).all() {
            return Err("it must lie inside the room's floor, clear of the walls".into());
        }
        if !(self.depth.is_finite() && self.depth > 0.) {
            return Err("depth must be over 0".into());
        }
        if catalog.panel(&self.panel).is_none() {
            return Err(format!("unknown panel {}", self.panel));
        }
        let inside = Aabb {
            min: low.extend(floor - self.depth),
            max: high.extend(floor),
        };
        let steps = self.steps.map_or(Ok(Vec::new()), |s| s.boxes(inside))?;
        let ramp = self.steps.zip(steps.first());
        let ramp = ramp.map(|(s, first)| s.ramp(inside, *first));
        Ok(Placed {
            inside,
            panel: self.panel.clone(),
            steps,
            ramp,
        })
    }
}

impl Steps {
    fn boxes(self, inside: Aabb) -> Result<Vec<Aabb>, String> {
        if !(self.height > 0. && self.height <= STEP_UP && self.depth >= self.height) {
            return Err(format!(
                "steps: height must be over 0 and at most the {STEP_UP} a player steps up, depth at least the height"
            ));
        }
        let deep = inside.max.z - inside.min.z;
        let count = (deep / self.height).ceil();
        let (axis, low) = self.side.axis();
        // The last step is the bottom itself.
        let runs = (count - 1.) * self.depth;
        if runs >= inside.max[axis] - inside.min[axis] {
            return Err(format!(
                "steps: they are {runs} long, longer than the basin"
            ));
        }
        let step = |n: usize| {
            let mut step = inside;
            step.max.z -= deep * n as f32 / count;
            let (from, to) = ((n - 1) as f32 * self.depth, n as f32 * self.depth);
            match low {
                true => {
                    (step.min[axis], step.max[axis]) =
                        (inside.min[axis] + from, inside.min[axis] + to);
                }
                false => {
                    (step.min[axis], step.max[axis]) =
                        (inside.max[axis] - to, inside.max[axis] - from);
                }
            }
            step
        };
        Ok((1..count as usize).map(step).collect())
    }

    /// The slope over the edges of the steps, of which `first` is the highest.
    fn ramp(self, inside: Aabb, first: Aabb) -> Brush {
        let (axis, low) = self.side.axis();
        let mut normal = Vec3::ZERO.with_z(self.depth);
        let rise = inside.max.z - first.max.z;
        normal[axis] = if low { rise } else { -rise };
        let normal = normal.normalize();
        let edge = if low { inside.min } else { inside.max }.with_z(inside.max.z);
        let mut ramp = inside.brush(PLAYER_CLIP);
        ramp.planes.push(Plane {
            normal,
            distance: normal.dot(edge),
        });
        ramp
    }
}

impl Side {
    /// The axis it lies across, and whether at its lower end.
    fn axis(self) -> (usize, bool) {
        match self {
            Side::MinX => (0, true),
            Side::MaxX => (0, false),
            Side::MinY => (1, true),
            Side::MaxY => (1, false),
        }
    }
}

impl Placed {
    /// Its hole in the floor.
    pub(crate) fn hole(&self) -> Hole {
        Hole::plain(self.inside.min.truncate(), self.inside.max.truncate())
    }

    /// Whether somebody who stands at `at` would be in it or over its edge.
    pub(crate) fn takes(&self, at: Vec2) -> bool {
        let (min, max) = (self.inside.min.truncate(), self.inside.max.truncate());
        at.cmpgt(min - CLEAR).all() && at.cmplt(max + CLEAR).all()
    }

    /// Adds its walls, bottom and steps.
    pub(crate) fn build(&self, catalog: &Catalog, world: &mut World) -> usize {
        let Some(panel) = catalog.panel(&self.panel) else {
            return 0;
        };
        for facing in SIDES {
            // Open at the top.
            if facing.axis != 2 || facing.sign > 0. {
                self.side(facing, panel, world);
            }
        }
        let sides = Sides {
            materials: SIDES.map(|_| panel.material.to_ascii_lowercase()),
            texture: panel.texture(),
        };
        for step in &self.steps {
            brush::add(world, *step, &sides, SOLID);
        }
        if let Some(ramp) = &self.ramp {
            clip(ramp.clone(), "tools/toolsplayerclip", world);
        }
        for fence in self.fences() {
            clip(fence.brush(NPC_CLIP), "tools/toolsnpcclip", world);
        }
        5 + self.steps.len()
    }

    /// Along its sides, inside: characters do not swim, and would take its steps for a way on.
    fn fences(&self) -> [Aabb; 4] {
        [(0, true), (0, false), (1, true), (1, false)].map(|(axis, low)| {
            let mut fence = self.inside;
            fence.max.z += FENCE;
            match low {
                true => fence.max[axis] = fence.min[axis] + SHELL,
                false => fence.min[axis] = fence.max[axis] - SHELL,
            }
            fence
        })
    }

    /// The face that looks `facing`, inwards, and the solid behind it.
    fn side(&self, facing: Facing, panel: &Panel, world: &mut World) {
        let (inside, axis) = (self.inside, facing.axis);
        let low = facing.sign > 0.;
        let at = if low {
            inside.min[axis]
        } else {
            inside.max[axis]
        };
        world.surfaces.push(panel.box_face(facing, at, inside));
        let mut slab = inside;
        for other in (0..2).filter(|other| *other != axis) {
            slab.min[other] -= SHELL;
            slab.max[other] += SHELL;
        }
        match low {
            true => (slab.min[axis], slab.max[axis]) = (at - SHELL, at),
            false => (slab.min[axis], slab.max[axis]) = (at, at + SHELL),
        }
        let solid = slab.brush(SOLID);
        let sides = vec![panel.material.to_ascii_lowercase(); solid.planes.len()];
        world.brush_side_materials.push(sides);
        world.brushes.push(solid);
    }
}

/// Adds a brush that nobody sees.
fn clip(brush: Brush, material: &str, world: &mut World) {
    let sides = vec![material.to_owned(); brush.planes.len()];
    world.brush_side_materials.push(sides);
    world.brushes.push(brush);
}

/// Every basin of a building.
pub(crate) fn of(building: &Building) -> impl Iterator<Item = &Placed> {
    let rooms = building.storeys.iter().flat_map(|storey| &storey.rooms);
    rooms.flat_map(|room| &room.basins)
}

/// Refuses a basin that reaches into a room of the storeys below.
pub(crate) fn check(building: &Building) -> Result<(), String> {
    for basin in of(building) {
        let around = basin.inside.expanded(SHELL - 0.01);
        for storey in &building.storeys {
            let under = storey.ceiling <= basin.inside.max.z && storey.ceiling > around.min.z;
            let meets = |min: [f32; 2], max: [f32; 2]| {
                around.min.truncate().cmplt(max.into()).all()
                    && around.max.truncate().cmpgt(min.into()).all()
            };
            if let Some(room) = storey.rooms.iter().find(|r| under && meets(r.min, r.max)) {
                return Err(format!(
                    "{}/{}: a basin of the storey above reaches into it",
                    storey.path, room.id
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(keys: &str) -> Result<Placed, String> {
        let catalog = Catalog::parse(crate::DESCRIPTORS).unwrap();
        let basin = format!(
            r#"{{ "min": [64, 64], "max": [256, 256], "depth": 72, "panel": "floor.tile"{keys} }}"#
        );
        let basin: Basin = serde_json::from_str(&basin).unwrap();
        basin.place((Vec2::ZERO, Vec2::splat(320.)), -96., &catalog)
    }

    fn solid(world: &World, at: Vec3) -> bool {
        contents(world, at) & SOLID != 0
    }

    fn contents(world: &World, at: Vec3) -> u32 {
        let holds = |b: &modkit_core::Brush| {
            let mut planes = b.planes.iter();
            planes.all(|p| p.normal.dot(at) <= p.distance)
        };
        let brushes = world.brushes.iter().filter(|b| holds(b));
        brushes.fold(0, |all, b| all | b.contents)
    }

    #[test]
    fn steps_lead_from_the_floor_to_the_bottom() {
        let pool = pool(r#", "steps": { "side": "max_y" }"#).unwrap();
        assert_eq!(pool.inside.min, Vec3::new(64., 64., -168.));
        let tops: Vec<f32> = pool.steps.iter().map(|s| s.max.z + 96.).collect();
        for (top, wanted) in tops.iter().zip([-14.4, -28.8, -43.2, -57.6]) {
            assert!((top - wanted).abs() < 0.001, "{tops:?}");
        }
        assert_eq!(tops.len(), 4);
        assert_eq!((pool.steps[0].min.y, pool.steps[0].max.y), (238., 256.));
        assert_eq!((pool.steps[3].min.y, pool.steps[3].max.y), (184., 202.));
        // The ramp goes through the edge of every step, and ends at the bottom.
        let slope = pool.ramp.unwrap().planes[6];
        for step in &pool.steps {
            let off = slope.normal.dot(Vec3::new(0., step.min.y, step.max.z)) - slope.distance;
            assert!(off.abs() < 0.001, "{off}");
        }
        assert!(slope.normal.z > 0.7, "walked up");
    }

    #[test]
    fn a_basin_is_a_shell_that_is_open_above() {
        let catalog = Catalog::parse(crate::DESCRIPTORS).unwrap();
        let mut world = World::default();
        pool("").unwrap().build(&catalog, &mut world);
        let solids = world.brushes.iter().filter(|b| b.contents == SOLID);
        assert_eq!((solids.count(), world.surfaces.len()), (5, 5));
        // Characters are kept out at the edge, above the floor as well.
        let fence = Vec3::new(66., 160., -60.);
        assert_eq!(contents(&world, fence), NPC_CLIP);
        assert_eq!(contents(&world, fence.with_x(62.)), 0);
        assert_eq!(world.brushes.len(), world.brush_side_materials.len());
        let solid = |at| solid(&world, at);
        assert!(!solid(Vec3::new(160., 160., -100.)) && !solid(Vec3::new(65., 65., -167.)));
        assert!(solid(Vec3::new(60., 160., -100.)) && solid(Vec3::new(160., 160., -170.)));
    }

    #[test]
    fn nobody_is_sent_to_stand_in_it() {
        let pool = pool("").unwrap();
        assert!(pool.takes(Vec2::splat(160.)) && pool.takes(Vec2::new(52., 160.)));
        assert!(!pool.takes(Vec2::new(44., 160.)));
    }

    /// Two storeys of one room, the upper one with a basin of `depth`.
    fn building(depth: u32) -> Result<World, String> {
        use modkit_core::world_extension::WorldExtension;
        let file = format!(
            r#"{{ "game": "hl2", "map": "m", "buildings": [{{ "building_id": "b", "kit": "room.basic", "storeys": [
                {{ "z": [-128, 0], "rooms": [{{ "room_id": "low", "min": [0, 0], "max": [320, 320] }}] }},
                {{ "z": [80, 208], "rooms": [{{ "room_id": "high", "min": [0, 0], "max": [320, 320], "basins":
                    [{{ "min": [64, 64], "max": [256, 256], "depth": {depth}, "panel": "floor.tile" }}] }}] }}] }}] }}"#
        );
        let extension = crate::MapExtensions::parse(crate::DESCRIPTORS, &[&file])?.dark();
        let mut world = World::default();
        extension.extend("hl2", "m", &mut world, &crate::NO_MODELS);
        Ok(world)
    }

    #[test]
    fn a_room_is_open_down_into_its_basin() {
        let world = building(60).unwrap();
        let solid = |z| solid(&world, Vec3::new(160., 160., z));
        assert!(!solid(76.) && !solid(24.), "through the floor");
        assert!(solid(16.), "its bottom");
        let sunk = |r: &&modkit_core::OpenedRegion| r.min.z == 20. && r.max.z == 80.;
        assert_eq!(world.opened.iter().filter(sunk).count(), 1);
        let error = building(100).err().unwrap();
        assert!(error.contains("reaches into it"), "{error}");
    }

    /// A turned building too: what it opens into is compared where it stands.
    #[test]
    fn a_building_behind_a_room_looks_out_where_that_room_does() {
        use modkit_core::world_extension::WorldExtension;
        for pose in ["", r#""pose": [400, 0, 90], "#] {
            let front = r#"{ "building_id": "front", "kit": "room.basic",
                "facades": [{ "facade_id": "f", "corner": [0, 0, 0], "facing": 270, "width": 320, "height": 128,
                    "openings": [{ "opening": "passage", "x": 100, "to": "a" }] }],
                "storeys": [{ "z": [0, 128], "rooms": [{ "room_id": "a", "min": [0, 16], "max": [320, 320] }] }] }"#;
            let behind = r#"{ "building_id": "behind", "kit": "room.basic",
                "facades": [{ "facade_id": "f", "corner": [0, 328, 0], "facing": 270, "width": 320, "height": 128,
                    "openings": [{ "opening": "passage", "x": 100, "to": "b" }] }],
                "storeys": [{ "z": [0, 128], "rooms": [{ "room_id": "b", "min": [0, 344], "max": [320, 600] }] }] }"#;
            let turned = |b: &str| b.replacen("{ ", &format!("{{ {pose}"), 1);
            let file = format!(
                r#"{{ "game": "hl2", "map": "m", "buildings": [{}, {}] }}"#,
                turned(front),
                turned(behind)
            );
            let extension = crate::MapExtensions::parse(crate::DESCRIPTORS, &[&file]);
            let mut world = World::default();
            let extension = extension.unwrap().dark();
            extension.extend("hl2", "m", &mut world, &crate::NO_MODELS);
            let first = world.opened[0].anchor;
            let near = |r: &modkit_core::OpenedRegion| r.anchor.distance(first) < 0.1;
            assert!(
                world.opened.len() == 4 && world.opened.iter().all(near),
                "{pose}{:?}",
                world.opened
            );
        }
    }

    #[test]
    fn what_cannot_be_a_basin_is_refused() {
        for (keys, why) in [
            (
                r#", "steps": { "side": "min_x", "height": 20 }"#,
                "steps up",
            ),
            (
                r#", "steps": { "side": "min_x", "depth": 60 }"#,
                "longer than the basin",
            ),
        ] {
            let error = pool(keys).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
    }
}
