//! Whom a scripted_sequence takes (SDK `scripted.cpp` FindScriptEntity, `ai_basenpc.cpp`
//! CanPlaySequence), and its search while there is nobody.

use super::sequences::SCRIPT_THINK;
use super::{glob, number, Pending, Scene};
use crate::ai::state::NpcState;
use modkit_core::{Entity, World};

/// SF_SCRIPT_OVERRIDESTATE: takes its actor out of a fight too.
const SF_SCRIPT_OVERRIDESTATE: u32 = 64;

impl Scene {
    /// The nearest actor of the script's `m_iszEntity` within its `m_flRadius` (0: anywhere) that
    /// can play it: by name (it may end in `*`), or by class where nobody has that name. One that another script has
    /// is the last resort.
    pub(super) fn find_script_actor(&self, world: &World, id: usize) -> Option<usize> {
        let script = self.ent(world, id);
        let wanted = script.get("m_iszEntity").unwrap_or("");
        let overrides = number(script, "spawnflags", 0.) as u32 & SF_SCRIPT_OVERRIDESTATE != 0;
        let radius = number(script, "m_flRadius", 0.);
        // Where the script is now: a dropship brings its own along.
        let mark = self.states[id].origin;
        let away = |i: usize| self.states[i].origin.distance_squared(mark);
        let near = |i: usize| radius <= 0. || away(i) < radius * radius;
        let nearest = |fits: &dyn Fn(&Entity) -> bool, named: bool| {
            let all = world.entities.iter().enumerate();
            let mut found = all
                .filter(|(i, e)| !self.states[*i].killed && e.is_actor() && fits(e) && near(*i))
                .map(|(i, _)| i)
                .peekable();
            found.peek()?;
            let busy = |i: usize| (self.states[i].scripted_by).is_some_and(|owner| owner != id);
            let able = found.filter(|&i| overrides || self.states[i].mind.plays_script(named));
            Some(able.min_by(|&a, &b| busy(a).cmp(&busy(b)).then(away(a).total_cmp(&away(b)))))
        };
        let named = |e: &Entity| {
            let name = e.get("targetname").filter(|name| !name.is_empty());
            name.is_some_and(|name| glob(wanted, name))
        };
        nearest(&named, true)
            .or_else(|| nearest(&|e| e.class().eq_ignore_ascii_case(wanted), false))
            .flatten()
    }

    /// Drops what the script has queued for itself: its next search or try.
    pub(super) fn stop_script_search(&mut self, id: usize) {
        let own = format!("#{id}");
        self.queue.retain(|p| p.caller != id || p.target != own);
    }

    /// CAI_ScriptedSequence::ScriptThink without an NPC: CancelScript (OnCancelSequence, and
    /// OnCancelFailedSequence for a script that never started) and another search in 1 s, so
    /// an actor a point_template spawns later is found (d1_trainstation_01's ss_luggageShove).
    /// The think rides the input queue under SCRIPT_THINK, which is not an entity input: not
    /// counted, not traced. The cancel of other scripts of the same name is not modeled.
    pub(super) fn retry_script_search(&mut self, id: usize) {
        self.fire(id, "OnCancelSequence", usize::MAX);
        self.fire(id, "OnCancelFailedSequence", usize::MAX);
        self.queue_script_input(id, SCRIPT_THINK, 1.);
    }

    /// Queues a script's own BeginSequence or MoveToPosition `delay` seconds from now.
    pub(super) fn queue_script_input(&mut self, id: usize, input: &str, delay: f64) {
        self.sequence += 1;
        self.queue.push(Pending {
            due: self.time + delay,
            sequence: self.sequence,
            target: format!("#{id}"),
            input: input.into(),
            parameter: String::new(),
            caller: id,
            activator: usize::MAX,
            opener: None,
        });
    }
}

/// What an NPC's mind leaves a script to take: its state, or idle when it is about to be.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mind(NpcState);

impl Mind {
    pub(crate) fn of(state: NpcState, ideal: NpcState) -> Self {
        Self(match ideal {
            NpcState::Idle => ideal,
            _ => state,
        })
    }

    /// CanPlaySequence: idle, or alert too for a script that names its NPC.
    fn plays_script(self, named: bool) -> bool {
        match self.0 {
            NpcState::None | NpcState::Idle => true,
            NpcState::Alert => named,
            // Of another script: the search takes it last.
            NpcState::Script => true,
            _ => false,
        }
    }
}
