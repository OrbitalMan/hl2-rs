//! The Use key on a citizen (Source SDK `npc_citizen17.cpp`, CNPC_Citizen::CommanderUse,
//! TogglePlayerSquadState and SpeakCommandResponse).

use super::{AiRuntime, PlayerState, Scene, World, PLAYER_SQUAD_NAME};
use crate::physics::Physics;

/// ShouldSpeakRadio: a citizen farther from the player than this talks over the radio.
const RADIO_RANGE: f32 = 384.;

impl AiRuntime {
    /// `npc_citizen_auto_player_squad_allow_use` (0 in the game's own configuration).
    pub fn set_squad_allow_use(&mut self, allow: bool) {
        self.commander.allow_use = allow;
    }

    /// `npc_citizen_auto_player_squad` (1 in the game's own configuration).
    pub fn set_autosquad(&mut self, auto: bool) {
        self.commander.manual = !auto;
    }

    /// True when the use is the squad's to answer: allowed, and a citizen who may join. He then
    /// gives no SimpleUse answer. With autosquadding on, Use only adds him; off, it toggles.
    pub(in crate::ai::runtime) fn commander_use(
        &mut self,
        id: usize,
        world: &World,
        scene: &mut Scene,
        physics: &Physics,
        player: PlayerState,
    ) -> bool {
        let precriminal = scene.globals.is_on("gordon_precriminal");
        let Some(actor) = self.actors.get(&id).filter(|a| a.citizen().is_some()) else {
            return false;
        };
        let member = actor.squad.as_deref() == Some(PLAYER_SQUAD_NAME);
        if !self.commander.allow_use || !self.citizen_can_join(world, scene, id, precriminal) {
            return false;
        }
        scene.fire(id, "OnPlayerUse", usize::MAX);
        self.ally.mark_greeted(id);
        if !self.commander.manual {
            if !member {
                self.join_player_squad(world, scene, id);
            }
        } else if member {
            // Said while still a member, so that he counts himself.
            self.command_response(id, "TLK_STOPFOLLOW", world, scene, physics, player);
            self.leave_player_squad(world, scene, id);
        } else {
            self.join_player_squad(world, scene, id);
            let concept = if self.command_goal_of(id).is_some() {
                "TLK_COMMANDED"
            } else {
                "TLK_STARTFOLLOW"
            };
            self.command_response(id, concept, world, scene, physics, player);
        }
        true
    }

    fn command_response(
        &mut self,
        id: usize,
        concept: &str,
        world: &World,
        scene: &mut Scene,
        physics: &Physics,
        player: PlayerState,
    ) {
        let seen = crate::ai::runtime::requests::seen_by(player, id, world, scene, physics);
        let members = (self.squads.get(PLAYER_SQUAD_NAME)).map_or(1, |s| s.num_members());
        let center = scene.states[id].origin + glam::Vec3::Z * 36.;
        let radio = center.distance(player.center()) > RADIO_RANGE;
        let mut facts = scene.response_facts(world, id);
        facts.push(("numselected".into(), members.to_string()));
        facts.push(("useradio".into(), u8::from(radio).to_string()));
        let Some(speaker) = self.speaker(id, world, scene, (player, seen), &facts) else {
            return;
        };
        let mut random = self.rolls();
        let answer = self.ally.speak(concept, &speaker, &mut random);
        self.utter(id, concept, answer, world, scene);
    }
}
