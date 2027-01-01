//! Ropes of a map that changes while it runs: all are strung anew when one of them differs, and
//! hang on in another light when only that changes.

use super::entities::Added;
use crate::rendering::ropes::{PreparedRopes, RopeMaterial, RopeMotion, rope_lights};
use bevy::ecs::system::SystemParam;
use bevy::prelude::{Assets, Commands, Entity, Mesh, MeshMaterial3d, Query, With};
use hl2_simulation::ropes::is_rope;
use modkit_core::World;
use source_assets::vpk::Vfs;
use std::sync::Arc;

pub(crate) enum Change {
    Strung(PreparedRopes),
    /// The light along each rope.
    Relit(Vec<Vec<glam::Vec3>>),
}

/// The new version's ropes, if they are not the running map's. A version is its map's own
/// entities and those its extensions add.
pub(super) fn changed(
    vfs: &Vfs,
    (old, old_added): (&World, &[Added]),
    (new, new_added): (&mut World, &[Added]),
    picmip: i32,
) -> Option<Change> {
    fn ropes(world: &World, added: &[Added]) -> Vec<Vec<(String, String)>> {
        let added = added.iter().map(|a| &a.entity);
        let ropes = world.entities.iter().chain(added).filter(|e| is_rope(e));
        ropes.map(|e| e.properties.clone()).collect()
    }
    let same = ropes(old, old_added) == ropes(new, new_added);
    // Versions that do not touch the map's light share it.
    let lit_alike = match (&old.lighting, &new.lighting) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    };
    if same && lit_alike {
        return None;
    }
    let own = new.entities.len();
    new.entities
        .extend(new_added.iter().map(|a| a.entity.clone()));
    let change = match same {
        true => Change::Relit(rope_lights(new)),
        false => {
            let mut prepared = PreparedRopes::load(vfs, new, picmip);
            // Only the map's own entities keep their numbers on the running map.
            prepared.untie(own);
            Change::Strung(prepared)
        }
    };
    new.entities.truncate(own);
    Some(change)
}

/// What the host draws of them.
#[derive(SystemParam)]
pub(crate) struct Strung<'w, 's> {
    commands: Commands<'w, 's>,
    drawn: Query<'w, 's, Entity, With<MeshMaterial3d<RopeMaterial>>>,
    hanging: Query<'w, 's, &'static RopeMotion>,
}

impl Strung<'_, '_> {
    pub(super) fn relight(&self, lights: &[Vec<glam::Vec3>], meshes: &mut Assets<Mesh>) {
        for rope in &self.hanging {
            rope.relight(lights, meshes);
        }
    }

    /// Takes the ropes down and puts `prepared` up.
    pub(super) fn replace(
        &mut self,
        prepared: PreparedRopes,
        poses: Vec<(glam::Vec3, glam::Quat)>,
        sampling: hl2_ui::config::TextureSampling,
    ) {
        for rope in &self.drawn {
            self.commands.entity(rope).despawn();
        }
        crate::rendering::ropes::install(prepared, poses, sampling, &mut self.commands);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use modkit_core::lighting::{AmbientSample, LightLeaf, LightingData};

    /// Another style lights the ropes as a load of it does, without stringing them anew.
    #[test]
    fn ropes_take_the_light_of_the_new_version() {
        let entity = |pairs: &[(&str, &str)]| modkit_core::Entity {
            properties: (pairs.iter())
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        };
        let lit = |light: f32| {
            let data = LightingData {
                root: -1,
                leaves: vec![LightLeaf {
                    contents: 0,
                    flags: 0,
                    mins: glam::Vec3::splat(-500.),
                    maxs: glam::Vec3::splat(500.),
                    ambient_count: 1,
                    ambient_first: 0,
                    sky_faces: Vec::new(),
                    brushes: Vec::new(),
                }],
                ambient: vec![AmbientSample {
                    cube: [glam::Vec3::splat(light); 6],
                    position: [128; 3],
                }],
                ..Default::default()
            };
            World {
                entities: vec![
                    entity(&[
                        ("classname", "move_rope"),
                        ("origin", "0 0 0"),
                        ("NextKey", "end"),
                    ]),
                    entity(&[
                        ("classname", "keyframe_rope"),
                        ("targetname", "end"),
                        ("origin", "100 0 0"),
                    ]),
                ],
                lighting: Some(Arc::new(data)),
                ..Default::default()
            }
        };
        let (day, mut night) = (lit(0.8), lit(0.1));
        let vfs = Vfs::default();
        let change = changed(&vfs, (&day, &[]), (&mut night, &[]), 0);
        let Some(Change::Relit(lights)) = change else {
            panic!("the ropes keep the light of before");
        };
        assert_eq!(lights, rope_lights(&night), "as a load gives");
        assert_ne!(lights, rope_lights(&day));
        let mut same = day.clone();
        assert!(changed(&vfs, (&day, &[]), (&mut same, &[]), 0).is_none());
    }
}
