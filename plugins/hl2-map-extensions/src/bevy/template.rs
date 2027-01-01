//! `map_ext template`: the survey of the running map is made, or read from its file, on a thread
//! of its own; the answer follows once it is there.

use super::{Done, Live};
use crate::survey::{self, installed, store};
use hl2_bevy::extensions::Context;
use hl2_map_edit::brush;
use std::path::Path;
use std::sync::PoisonError;
use std::thread::JoinHandle;

/// The lines of an answer, or what went wrong.
pub(super) type Answer = Result<Vec<String>, String>;

/// The game and name of the running map.
fn shown(context: &Context<'_>) -> Option<(String, String)> {
    let game = context.gameplay.as_deref()?;
    let shown = context.console.as_deref()?.source.loaded_map.as_ref()?;
    Some((shown.game.clone(), game.world.name.clone()))
}

impl Live {
    pub(super) fn template(
        &mut self,
        context: &Context<'_>,
        what: Option<String>,
    ) -> Result<Done, String> {
        const NO_MAP: &str = "map_ext template: no map is loaded";
        let game = context.gameplay.as_deref().ok_or(NO_MAP)?;
        let vfs = self.vfs.clone().ok_or(NO_MAP)?;
        let (name, map) = shown(context).ok_or(NO_MAP)?;
        let (eye, forward) = (context.simulation.eye(), context.simulation.forward());
        let what = what.unwrap_or_else(|| {
            let range = hl2_map_edit::command::LOOK_RANGE;
            let hit = brush::hit(&game.world, (eye, forward), range, brush::VISIBLE);
            let [x, y, z] = hit.map_or(eye, |hit| hit.point).to_array();
            format!("{x},{y},{z}")
        });
        let taken = survey::taken(&game.world);
        let folder = Path::new(store::FOLDER);
        // The first time takes some seconds, and whoever asked may not wait for it.
        let first = (!store::file(folder, &name, &map).is_file())
            .then(|| format!("map_ext template: measuring {map}; ask again if no answer follows"));
        let work = move || {
            let survey = installed::of(&vfs, folder, (&name, &map), false)?;
            let file = store::file(folder, &name, &map).display().to_string();
            survey.asked(&file, &what, Some(&taken))
        };
        self.answer(work)?;
        Ok(Done::Report(first.into_iter().collect()))
    }

    /// Keeps with the running map's template what the words say.
    pub(super) fn record(
        &mut self,
        context: &Context<'_>,
        words: Vec<String>,
    ) -> Result<Done, String> {
        const NO_MAP: &str = "map_ext template: no map is loaded";
        let vfs = self.vfs.clone().ok_or(NO_MAP)?;
        let (name, map) = shown(context).ok_or(NO_MAP)?;
        let recording = self.recording.clone();
        self.answer(move || {
            let _alone = recording.lock().unwrap_or_else(PoisonError::into_inner);
            let folder = Path::new(store::FOLDER);
            let survey = installed::of(&vfs, folder, (&name, &map), false)?;
            let said = store::record((folder, &name, &map), &survey, &words);
            said.map(|line| vec![format!("map_ext template: {line}")])
        })?;
        Ok(Done::Report(Vec::new()))
    }

    /// Measures the wall under the crosshair; one that the template lacks is added to it.
    pub(super) fn wall(&self, context: &Context<'_>) -> Result<Done, String> {
        const NO_MAP: &str = "map_ext wall: no map is loaded";
        let game = context.gameplay.as_deref().ok_or(NO_MAP)?;
        let (name, map) = shown(context).ok_or(NO_MAP)?;
        let ray = (context.simulation.eye(), context.simulation.forward());
        let known = self.extensions.surveyed(&name, &map)?;
        let (mut lines, new) = crate::measure::report(&game.world, ray, known.as_deref())?;
        if let Some(wall) = new {
            let _alone = { self.recording.lock() }.unwrap_or_else(PoisonError::into_inner);
            let folder = Path::new(store::FOLDER);
            lines.push(format!(
                "map_ext wall: the template lacked it: {}",
                store::record_wall((folder, &name, &map), wall)?
            ));
        }
        Ok(Done::Report(lines))
    }

    /// Has the lines that `work` comes to printed once they are there.
    fn answer(&mut self, work: impl FnOnce() -> Answer + Send + 'static) -> Result<(), String> {
        let thread = std::thread::Builder::new().name("hl2-map-template".into());
        let answer = thread.spawn(work).map_err(|e| e.to_string())?;
        self.templates.push_back(answer);
        Ok(())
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
