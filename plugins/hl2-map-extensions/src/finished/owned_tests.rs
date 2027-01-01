//! The installed Station 02 with a draft first, and with its light from one bake.

use super::{Progress, Shapes};
use crate::station_tests::{STATION, installed_files, installed_station};
use crate::{Library, MapExtensions};
use modkit_core::World;
use modkit_core::world_extension::WorldExtension;
use source_assets::{install, vpk::Vfs};
use std::sync::Arc;

fn built(own: &MapExtensions) -> World {
    let mut world = installed_station().clone();
    own.extend("hl2", STATION, &mut world, installed_files());
    own.on_screen(STATION);
    world
}

#[test]
#[ignore = "needs the owned installation"]
fn owned_station_s_finished_light_after_a_draft_is_that_of_one_bake() {
    let files = Vfs::mount_game(&install::discover().unwrap(), "hl2").unwrap();
    let shapes: Shapes = Arc::new(files);
    for style in ["default", "night"] {
        let started = || {
            let own = MapExtensions::builtin().unwrap();
            let library = Library::clone(&own.state().library).using(style).unwrap();
            own.state().library = Arc::new(library);
            own
        };
        let whole = built(&started());
        let own = started();
        own.draft_light();
        let draft = built(&own);
        let now = |work: Box<dyn FnOnce() + Send>| {
            work();
            Ok(())
        };
        assert!(matches!(
            own.finish_light(&shapes, &now),
            Progress::UnderWay
        ));
        let Progress::Made(made) = own.finish_light(&shapes, &now) else {
            panic!("no light");
        };
        own.show_light(made);
        let finished = built(&own);
        let text = |e| format!("{e:?}");
        let (a, b): (Vec<_>, Vec<_>) = (
            draft.entities.iter().map(text).collect(),
            finished.entities.iter().map(text).collect(),
        );
        for e in a.iter().filter(|e| !b.contains(e)).take(6) {
            eprintln!("{style} only in the draft: {e}");
        }
        for e in b.iter().filter(|e| !a.contains(e)).take(6) {
            eprintln!("{style} only in the finished: {e}");
        }
        let (finished, whole) = (format!("{finished:?}"), format!("{whole:?}"));
        assert!(finished == whole, "{style}");
    }
}
