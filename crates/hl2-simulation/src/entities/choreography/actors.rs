//! Whom a scene's actor names stand for. A scene may start in the tick that creates its actor
//! (d1_trainstation_05's Alyx comes from a template maker as lcs_alyxgreet04 starts), so every
//! event looks its actor up again while there is none, or once the one found has died (SDK
//! sceneentity.cpp CSceneEntity::FindNamedActor).
use super::super::{glob, resolve_target_slot, scene_actor_class, Choreography, Scene};
use crate::npc::MoveStyle;
use modkit_core::World;
use source_assets::scenes::{Event, EventType};
use std::collections::BTreeSet;

/// What a map's scripts and scenes have actors play, for an actor loaded after the map.
#[derive(Clone, Debug, Default)]
pub struct MapSequences {
    pub played: BTreeSet<String>,
    /// Those of them that move an actor to a mark.
    pub moves: BTreeSet<String>,
}

/// The sequence an event moves its actor with, when its style is no activity.
fn custom_move(event: &Event) -> Option<&str> {
    let style = event.parameters[1].split_whitespace().next().unwrap_or("");
    let custom = matches!(MoveStyle::parse(style), Ok(MoveStyle::Custom(_)));
    (event.kind == EventType::MoveTo && custom).then_some(style)
}

impl Scene {
    /// Every sequence that the map, its scripts and its scenes name for anyone.
    pub fn map_sequences(&self, world: &World) -> MapSequences {
        let scripts = (world.entities.iter())
            .filter(|e| e.class() == "scripted_sequence" && e.get("m_fMoveTo") == Some("3"))
            .filter(|e| !crate::entities::custom_move_walks(e))
            .filter_map(|e| e.get("m_iszCustomMove"));
        let events = || (self.choreography.values()).flat_map(|scene| &scene.data.events);
        let moves = scripts.chain(events().filter_map(custom_move));
        let moves: BTreeSet<String> = moves.map(|name| name.trim().to_lowercase()).collect();
        let played = events()
            .filter(|e| matches!(e.kind, EventType::Sequence | EventType::Gesture))
            .map(|e| e.parameters[0].to_lowercase())
            .filter(|name| !name.is_empty())
            .chain(source_assets::models::ai_activities::placed_sequences(
                world,
            ))
            .chain(moves.iter().cloned());
        MapSequences {
            played: played.collect(),
            moves,
        }
    }

    /// Something that a scene names and the map does not have, or that no actor can do yet.
    pub(super) fn scene_lacks(&mut self, world: &World, scene: usize, what: &str, name: &str) {
        let file = self.ent(world, scene).get("SceneFile").unwrap_or("");
        let detail = format!("{file} {name}");
        self.unsupported_detail("logic_choreographed_scene", what, detail.trim());
    }

    /// The actor of an event about to start, kept for the scene's later events; none when
    /// nothing alive has its name, and the event does not run.
    pub(super) fn find_event_actor(
        &self,
        world: &World,
        scene: usize,
        playing: &Choreography,
        event: &Event,
        actors: &mut [Option<usize>],
    ) {
        let Some(actor) = event.actor else { return };
        if actors[actor].is_none_or(|kept| self.states[kept].dead()) {
            // `!activator` stays whoever started the scene.
            let started_by = actors[actor].unwrap_or(usize::MAX);
            let name = &playing.data.actors[actor].name;
            actors[actor] = Self::spoken_actor(scene, playing, name)
                .or_else(|| self.scene_actor(world, scene, name, started_by));
        }
    }

    /// The sequences this map's scenes may move `actor` with (a MOVETO style that is no
    /// activity), to load their root motion before the scenes run.
    pub(crate) fn scene_move_sequences(&self, world: &World, actor: usize) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for (&id, scene) in &self.choreography {
            for event in &scene.data.events {
                let Some(style) = custom_move(event) else {
                    continue;
                };
                if event.actor.is_some_and(|a| {
                    let name = &scene.data.actors[a].name;
                    self.scene_actor_candidates(world, id, name)
                        .contains(&actor)
                }) {
                    names.insert(style.to_owned());
                }
            }
        }
        names
    }

    /// Every actor-class entity a scene actor name can resolve to, including killed and
    /// template-pending ones (`!activator` is unknown before playback and resolves to none).
    pub(super) fn scene_actor_candidates(
        &self,
        world: &World,
        scene: usize,
        name: &str,
    ) -> Vec<usize> {
        let name = resolve_target_slot(world, scene, name).to_lowercase();
        world
            .entities
            .iter()
            .enumerate()
            .filter(|(_, entity)| {
                scene_actor_class(entity.class())
                    && entity
                        .get("targetname")
                        .is_some_and(|target| glob(&name, &target.to_lowercase()))
            })
            .map(|(id, _)| id)
            .collect()
    }

    /// The first entity the actor name stands for.
    pub(in crate::entities) fn scene_actor(
        &self,
        world: &World,
        scene: usize,
        name: &str,
        activator: usize,
    ) -> Option<usize> {
        let name = resolve_target_slot(world, scene, name);
        if name.eq_ignore_ascii_case("!activator") {
            return (activator < self.states.len()).then_some(activator);
        }
        world
            .entities
            .iter()
            .enumerate()
            .find(|(id, entity)| {
                !self.states[*id].killed
                    && scene_actor_class(entity.class())
                    && entity
                        .get("targetname")
                        .is_some_and(|target| glob(&name.to_lowercase(), &target.to_lowercase()))
            })
            .map(|(id, _)| id)
    }
}
