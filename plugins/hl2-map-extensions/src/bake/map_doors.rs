//! The model doors of a map with map files, its own too: each side is lit as the walls around it
//! are, where the engine lights a door from one point inside its frame.

use glam::{Quat, Vec3};
use modkit_core::world_extension::{ModelShapes, Sides};
use modkit_core::{Entity, World};
use std::collections::BTreeMap;

/// Has both sides of every model door lit by what comes to them. One of a map file keeps the light
/// baked for it while it is closed.
pub(crate) fn light_sides(world: &mut World, models: &dyn ModelShapes) {
    let mut shapes = BTreeMap::<String, Option<[Vec3; 2]>>::new();
    for (id, door) in world.entities.iter().enumerate() {
        if door.class() != crate::format::MODEL_DOOR || door.get("lightingorigin").is_some() {
            continue;
        }
        let panel = super::scene::panel(door).map(|(panel, _)| [panel.min, panel.max]);
        let panel = panel.or_else(|| {
            let model = door.get("model")?.to_ascii_lowercase();
            let shape = shapes.entry(model);
            let shape = *shape.or_insert_with_key(|model| models.idle_box(model));
            let scale = crate::placed::model_scale(door);
            shape.map(|shape| shape.map(|corner| corner * scale))
        });
        let Some([min, max]) = panel else {
            continue;
        };
        let baked = world.model_ambient.contains_key(&id);
        let first = baked.then(|| (door.origin(), turn(door)));
        let light = world.model_ambient.entry(id).or_default();
        light.sides = Some(Sides { min, max, first });
    }
}

/// How an entity is turned as the map starts.
pub(crate) fn turn(entity: &Entity) -> Quat {
    let angles = entity.get("angles").and_then(modkit_core::parse_vec3);
    let [pitch, yaw, roll] = angles.unwrap_or_default().to_array().map(f32::to_radians);
    Quat::from_rotation_z(yaw) * Quat::from_rotation_y(pitch) * Quat::from_rotation_x(roll)
}
