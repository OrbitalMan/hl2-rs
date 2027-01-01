//! The finished light of a running map that started with a draft: made beside the game, and put in
//! as a change of the map that touches nothing else.

use super::Live;
use crate::finished::{Progress, Shapes};
use hl2_bevy::extensions::Context;

fn spawn(work: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    hl2_bevy::priority::spawn_background("hl2-map-light", work).map(|_| ())
}

impl Live {
    /// Called every frame; there is something to do only while a map waits for its light.
    pub(super) fn finish_light(&mut self, context: &mut Context<'_>) {
        if !self.light_waits || self.swapping || context.simulation.loading {
            return;
        }
        let Some(shapes) = self.vfs.clone().map(|vfs| vfs as Shapes) else {
            return;
        };
        let made = match self.extensions.finish_light(&shapes, &spawn) {
            Progress::UnderWay => return,
            Progress::Nothing => None,
            Progress::Made(made) => Some(made),
            Progress::Failed(why) => {
                self.extensions
                    .report(format!("map_ext: no finished light: {why}"));
                None
            }
        };
        self.light_waits = false;
        // Behind the menu the draft stays; the light is kept for the next time.
        let playing = !context.simulation.background_level;
        let game = context.gameplay.as_deref_mut().filter(|_| playing);
        let shown = self.extensions.shown();
        if let Some(((game, shown), made)) = game.zip(shown).zip(made) {
            self.extensions.show_light(made);
            game.swap_world(shown, false);
            (self.swapping, self.finishing) = (true, true);
        }
        if let Some(ui) = context.console.as_deref_mut() {
            let lines = self.extensions.take_report();
            lines.into_iter().for_each(|line| ui.source.log(line));
        }
    }
}
