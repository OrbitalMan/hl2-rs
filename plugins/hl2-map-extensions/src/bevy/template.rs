//! `map_ext template`: the survey of the running map is made, or read from its file, on a thread
//! of its own; the answer follows once it is there.

use super::{Done, Live};
use crate::survey::{self, installed};
use hl2_bevy::extensions::Context;
use hl2_map_edit::brush;
use std::path::Path;
use std::thread::JoinHandle;

/// The lines of an answer, or what went wrong.
pub(super) type Answer = Result<Vec<String>, String>;

impl Live {
    pub(super) fn template(
        &mut self,
        context: &Context<'_>,
        what: Option<String>,
    ) -> Result<Done, String> {
        const NO_MAP: &str = "map_ext template: no map is loaded";
        let game = context.gameplay.as_deref().ok_or(NO_MAP)?;
        let vfs = self.vfs.clone().ok_or(NO_MAP)?;
        let console = context.console.as_deref();
        let shown = console.and_then(|ui| ui.source.loaded_map.as_ref());
        let name = shown.map(|map| map.game.clone()).ok_or(NO_MAP)?;
        let map = game.world.name.clone();
        let (eye, forward) = (context.simulation.eye(), context.simulation.forward());
        let what = what.unwrap_or_else(|| {
            let range = hl2_map_edit::command::LOOK_RANGE;
            let hit = brush::hit(&game.world, (eye, forward), range, brush::VISIBLE);
            let [x, y, z] = hit.map_or(eye, |hit| hit.point).to_array();
            format!("{x},{y},{z}")
        });
        let taken = survey::taken(&game.world);
        let folder = Path::new(installed::FOLDER);
        // The first time takes some seconds, and whoever asked may not wait for it.
        let first = (!installed::file(folder, &name, &map).is_file())
            .then(|| format!("map_ext template: measuring {map}; ask again if no answer follows"));
        let work = move || {
            installed::of(&vfs, folder, (&name, &map)).and_then(|(survey, _)| {
                let file = installed::file(folder, &name, &map);
                survey.asked(&file.display().to_string(), &what, Some(&taken))
            })
        };
        let thread = std::thread::Builder::new().name("hl2-map-template".into());
        let answer = thread.spawn(work).map_err(|e| e.to_string())?;
        self.templates.push_back(answer);
        Ok(Done::Report(first.into_iter().collect()))
    }

    /// Prints the answers that are there, in the order they were asked for.
    pub(super) fn tell_templates(&mut self, context: &mut Context<'_>) {
        while self.templates.front().is_some_and(JoinHandle::is_finished) {
            let told = self.templates.pop_front().map(JoinHandle::join);
            let told = told.and_then(Result::ok);
            let told = told.unwrap_or_else(|| Err("map_ext template: it failed".into()));
            self.finish(context, told.map(Done::Report));
        }
    }
}
