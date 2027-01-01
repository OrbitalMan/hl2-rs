//! The daylight of a style that has its sun elsewhere than the map's compiler had it: the map's
//! record of what shines is turned into the style's, and the light of the map is made from that.

use crate::bake::lights::strength;
use crate::entities::{EntityEdit, Op};
use crate::geometry::Aabb;
use crate::styles::Materials;
use glam::Vec3;
use hl2_map_edit::baked;
use modkit_core::lighting::{EmitType, LightingData, WorldLight};
use modkit_core::{Entity, Surface, World};
use std::sync::Arc;

/// How far a recorded light may be from what it is of.
const AT: f32 = 1.;

/// The way the sun's light goes, and what its light and that of the sky are of the map's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Daylight {
    pub(crate) way: Vec3,
    pub(crate) sun: Vec3,
    pub(crate) sky: Vec3,
}

/// What the files and the style in use change that gives light.
pub(crate) struct Changes<'a> {
    pub(crate) entities: Vec<&'a EntityEdit>,
    pub(crate) materials: &'a Materials,
}

impl Daylight {
    /// Has the record say what shines in the style. Its light samples have no light then: they get
    /// it with the faces.
    pub(crate) fn turn(&self, world: &mut World, changes: &Changes) {
        let Some(mut lighting) = world.lighting.take() else {
            return;
        };
        let own = Arc::make_mut(&mut lighting);
        let out = changes.put_out(world);
        own.lights.retain(|light| {
            light.kind != EmitType::Surface || !out.iter().any(|face| face.gives(light))
        });
        for light in &mut own.lights {
            match light.kind {
                EmitType::Sky => {
                    light.normal = self.way;
                    light.intensity *= self.sun;
                }
                EmitType::SkyAmbient => light.intensity *= self.sky,
                // Its light on the faces is the compiler's, which is kept.
                _ if light.style != 0 => {}
                // What is out stays in the record: an entity that is in none is taken for new.
                _ => light.intensity *= changes.of_lamp(world, light),
            }
        }
        own.ambient
            .iter_mut()
            .for_each(|sample| sample.cube = [Vec3::ZERO; 6]);
        unblock(own);
        world.lighting = Some(lighting);
    }
}

/// `tools/toolsblocklight` brushes (opaque, not solid and not moveable) keep daylight out of gaps
/// such as those round doors while a map is compiled; models beside them would stand in the dark.
pub(crate) fn unblock(lighting: &mut LightingData) {
    const SOLID_OR_MOVEABLE: u32 = 0x1 | 0x4000;
    let brushes = &lighting.brushes;
    let stands = |id: &u32| {
        let brush = brushes.get(*id as usize);
        brush.is_none_or(|b| b.contents & SOLID_OR_MOVEABLE != 0)
    };
    lighting
        .leaves
        .iter_mut()
        .for_each(|leaf| leaf.brushes.retain(stands));
    lighting.build_index();
}

/// A triangle of a face that no longer shines as the map's compiler saw it.
struct Dark {
    corners: [Vec3; 3],
    normal: Vec3,
    bounds: Aabb,
}

impl Dark {
    fn of(face: &Surface, by: Vec3) -> impl Iterator<Item = Self> {
        face.indices.as_chunks::<3>().0.iter().map(move |triangle| {
            let corners = triangle.map(|i| face.vertices[i as usize].position + by);
            let [a, b, c] = corners;
            let bounds = Aabb {
                min: a.min(b).min(c),
                max: a.max(b).max(c),
            };
            Self {
                corners,
                normal: face.vertices[triangle[0] as usize].normal,
                bounds: bounds.expanded(AT),
            }
        })
    }

    /// Whether a recorded light is that of this face.
    fn gives(&self, light: &WorldLight) -> bool {
        self.bounds.contains(light.origin)
            && self.normal.dot(light.normal) > 0.9
            && baked::closest(self.corners, light.origin).distance(light.origin) < AT
    }
}

impl Changes<'_> {
    fn removes(&self, entity: &Entity) -> bool {
        self.of(entity).any(|edit| edit.op == Op::Remove)
    }

    fn of(&self, entity: &Entity) -> impl Iterator<Item = &EntityEdit> {
        let id = entity.get("hammerid").and_then(|id| id.parse::<u32>().ok());
        let edits = self.entities.iter().copied();
        edits.filter(move |edit| id.is_some() && edit.hammerid == id)
    }

    /// The faces that shone by day and do not now: those with another material in the style, such
    /// as the window panes of a night, and those of entities that are gone. What a replacement
    /// glows is too little to light a room.
    fn put_out(&self, world: &World) -> Vec<Dark> {
        let replaced = |face: &&Surface| self.materials.of(&face.material).is_some();
        let own = world.surfaces.iter().filter(replaced);
        let mut out: Vec<Dark> = own.flat_map(|face| Dark::of(face, Vec3::ZERO)).collect();
        for entity in &world.entities {
            let id = entity
                .get("model")
                .and_then(|model| model.strip_prefix('*'));
            let id = id.and_then(|id| id.parse::<usize>().ok());
            let Some(model) = world.brush_models.iter().find(|model| Some(model.id) == id) else {
                continue;
            };
            let gone = self.removes(entity);
            let faces = model.surfaces.iter().filter(|face| gone || replaced(face));
            out.extend(faces.flat_map(|face| Dark::of(face, entity.origin())));
        }
        out
    }

    /// What a recorded lamp shines of what it did: none if its entity is gone, and as much as its
    /// `_light` was changed.
    fn of_lamp(&self, world: &World, light: &WorldLight) -> Vec3 {
        let at =
            |e: &&Entity| crate::circuits::is_light(e) && e.origin().distance(light.origin) < AT;
        let Some(entity) = world.entities.iter().find(at) else {
            return Vec3::ONE;
        };
        self.of(entity).fold(Vec3::ONE, |share, edit| {
            let now = edit.keys.get("_light").and_then(|now| strength(now));
            let was = entity.get("_light").and_then(strength);
            match (edit.op, now.zip(was)) {
                (Op::Remove, _) => Vec3::ZERO,
                (_, Some((now, was))) => now / was.max(Vec3::splat(1e-6)),
                _ => share,
            }
        })
    }
}
