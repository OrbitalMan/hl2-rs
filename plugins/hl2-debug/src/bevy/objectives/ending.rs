//! What a plan set up as it was loaded and puts back once, however it ends.
use crate::objectives::Plan;
use hl2_bevy::ui_host::Console;

/// The end of the plan in hand; empty without one, and after it ran.
#[derive(Default)]
pub(super) struct Ending {
    lines: Vec<String>,
    /// Console variables and the values they had.
    kept: Vec<(String, String)>,
}

/// Runs console lines, their effects outside this hook as every contributor's.
pub(super) fn run(ui: &mut Console, lines: &[String]) {
    for line in lines {
        for effect in ui.source.execute(line) {
            ui.source.defer(effect);
        }
    }
}

impl Ending {
    /// Notes what `plan` has to put back, then runs its `on_load`.
    pub(super) fn begin(plan: &Plan, ui: &mut Console) -> Self {
        let value = |name: &String| Some((name.clone(), ui.source.cvar_value(name)?));
        let ending = Self {
            lines: plan.on_end.clone(),
            kept: plan.keep.iter().filter_map(value).collect(),
        };
        run(ui, &plan.on_load);
        ending
    }
    pub(super) fn run(&mut self, ui: &mut Console) {
        let Self { lines, kept } = std::mem::take(self);
        run(ui, &lines);
        let back = kept.iter().map(|(name, value)| format!("{name} {value}"));
        run(ui, &back.collect::<Vec<_>>());
    }
}
