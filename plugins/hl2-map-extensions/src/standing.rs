//! The brush entities that stood before a style: doors, frames and boards of the map and of its
//! files. Their light is on pages like the walls', so the lamps of a style shine on them too.

use crate::bake::Before;
use glam::Vec3;
use modkit_core::World;
use std::collections::BTreeMap;

/// Copies their lit faces to the end of the world's, where they stand, for the next bake, which
/// writes their light where it is. `Before::end_standing` takes them out again.
pub(crate) fn lend(world: &mut World, before: &mut Before) {
    let first = world.surfaces.len();
    let entities = &world.entities[..before.entities()];
    let places: BTreeMap<usize, Vec3> = entities
        .iter()
        .filter(|e| e.class() != "info_null")
        .filter_map(|e| Some((e.get("model")?.strip_prefix('*')?.parse().ok()?, e.origin())))
        .collect();
    for model in &world.brush_models {
        let Some(&origin) = places.get(&model.id) else {
            continue;
        };
        for face in model.surfaces.iter().filter(|s| s.lightmap.is_some()) {
            let mut face = face.clone();
            face.vertices.iter_mut().for_each(|v| v.position += origin);
            world.surfaces.push(face);
        }
    }
    before.stand(&world.surfaces[first..], first);
}
