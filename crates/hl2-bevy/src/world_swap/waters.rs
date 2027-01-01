//! Water that an extension adds (`func_water_analog`), when it comes back to the running map. What
//! draws it is made by a load (its reflection, what an eye in it sees), so it stays, hidden, when
//! the water goes, and is given to the same water again. Any other water needs a load.

use super::entities::Added;
use crate::gameplay::Gameplay;
use crate::rendering::{SourceEntity, water::WaterBody};
use bevy::ecs::system::SystemParam;
use bevy::prelude::{Commands, Entity, Query};
use modkit_core::{BrushModel, World};
use std::collections::BTreeMap;

const CLASS: &str = "func_water_analog";

/// Everything that tells one water from another, whatever number its model has.
fn key(entity: &modkit_core::Entity, model: &BrushModel) -> String {
    let own = entity.properties.iter();
    let own = own.filter(|(key, _)| !key.eq_ignore_ascii_case("model"));
    let own: Vec<_> = own.collect();
    let faces = model.surfaces.iter();
    let faces = faces.map(|s| (&s.material, s.vertices.iter().map(|v| (v.position, v.uv))));
    let faces: Vec<_> = (faces.map(|(name, at)| (name, at.collect::<Vec<_>>()))).collect();
    format!("{own:?}{:?}{faces:?}", model.brushes)
}

/// The waters that went, which can come back, by what they are: each with its entity.
pub(crate) type Gone = BTreeMap<String, usize>;

/// Whether the running map still has what draws `added`.
pub(super) fn comes_back(added: &Added, gone: &Gone) -> bool {
    let water = added.entity.class().eq_ignore_ascii_case(CLASS);
    let model = added.brush.as_ref().filter(|_| water);
    model.is_some_and(|model| gone.contains_key(&key(&added.entity, model)))
}

/// What the host draws of moving water.
#[derive(SystemParam)]
pub(crate) struct Drawn<'w, 's> {
    commands: Commands<'w, 's>,
    draws: Query<'w, 's, (Entity, &'static SourceEntity), bevy::prelude::With<WaterBody>>,
}

impl Drawn<'_, '_> {
    pub(super) fn gone(&self, game: &Gameplay) -> Gone {
        let killed = |id: &usize| game.scene.states.get(*id).is_some_and(|s| s.killed);
        let ids = self.draws.iter().map(|(_, owner)| owner.0).filter(killed);
        ids.filter_map(|id| Some((key_of(&game.world, id)?, id)))
            .collect()
    }

    /// Gives the waters that came since `gone` was read what drew them before.
    pub(super) fn give_back(&mut self, gone: &Gone, world: &World, first_new: usize) {
        for id in first_new..world.entities.len() {
            let before = key_of(world, id).and_then(|key| gone.get(&key));
            let Some(before) = before else { continue };
            for (draw, _) in self.draws.iter().filter(|(_, owner)| owner.0 == *before) {
                self.commands.entity(draw).insert(SourceEntity(id));
            }
        }
    }
}

fn key_of(world: &World, id: usize) -> Option<String> {
    let entity = &world.entities[id];
    let water = entity.class().eq_ignore_ascii_case(CLASS);
    let model = world.brush_model_of(entity).filter(|_| water)?;
    Some(key(entity, model))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use modkit_core::{Brush, Liquids};
    use std::sync::Arc;

    fn pool(model: usize, depth: f32) -> Added {
        let keys = [
            ("classname", CLASS.to_owned()),
            ("targetname", "pool".to_owned()),
            ("model", format!("*{model}")),
        ];
        let (mins, maxs) = (glam::Vec3::splat(-8.), glam::Vec3::new(8., 8., depth));
        Added {
            entity: modkit_core::Entity {
                properties: keys.map(|(k, v)| (k.to_owned(), v)).into(),
            },
            background: false,
            brush: Some(BrushModel {
                id: model,
                surfaces: Vec::new(),
                brushes: vec![Brush::cuboid(mins, maxs, 0x20)],
                mins,
                maxs,
            }),
            instance: None,
            ambient: None,
        }
    }

    #[test]
    fn water_that_comes_back_is_drawn_by_what_drew_it_before() {
        let world = |pools: &[Added]| World {
            entities: pools.iter().map(|p| p.entity.clone()).collect(),
            brush_models: pools.iter().filter_map(|p| p.brush.clone()).collect(),
            ..Default::default()
        };
        let mut app = bevy::prelude::World::new();
        let draw = app.spawn((
            SourceEntity(0),
            WaterBody::around(Arc::new(Liquids::default())),
        ));
        let draw = draw.id();
        let mut game = Gameplay::synthetic(world(&[pool(1, 8.)]));
        let read = |app: &mut bevy::prelude::World, game: Gameplay| {
            app.insert_resource(game);
            let gone = app.run_system_once(|drawn: Drawn, game: bevy::prelude::Res<Gameplay>| {
                drawn.gone(&game)
            });
            (gone.unwrap(), app.remove_resource::<Gameplay>().unwrap())
        };
        let (gone, back) = read(&mut app, game);
        assert!(gone.is_empty(), "it is there");
        game = back;
        game.scene.states[0].killed = true;
        let (gone, _) = read(&mut app, game);
        assert!(
            comes_back(&pool(5, 8.), &gone),
            "its model has another number"
        );
        assert!(!comes_back(&pool(1, 16.), &gone), "a deeper one");
        let now = world(&[pool(1, 8.), pool(5, 8.)]);
        app.run_system_once(move |mut drawn: Drawn| drawn.give_back(&gone, &now, 1))
            .unwrap();
        assert_eq!(app.get::<SourceEntity>(draw).unwrap().0, 1);
    }
}
