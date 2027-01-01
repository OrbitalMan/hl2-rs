//! A map that starts with a draft of its light and gets the finished one later.

use super::kept::{Folder, extensions, file, light_of, set};
use super::*;
use crate::MapExtensions;
use crate::finished::{Progress, Shapes};
use modkit_core::world_extension::WorldExtension;
use std::cell::RefCell;

/// Bakes that were asked for and are not done yet.
#[derive(Default)]
struct Bench(RefCell<Vec<Box<dyn FnOnce() + Send>>>);

impl Bench {
    fn ask(&self, own: &MapExtensions) -> Progress {
        let shapes: Shapes = Arc::new(models());
        own.finish_light(&shapes, &|work| {
            self.0.borrow_mut().push(work);
            Ok(())
        })
    }
    /// How many were asked for; they are done now.
    fn work(&self) -> usize {
        let works = self.0.take();
        works.into_iter().map(|work| work()).count()
    }
}

/// A game where maps start with drafts, and the ground with more light than the sun's.
fn game(folder: Option<&Folder>, text: &str) -> (MapExtensions, World) {
    let own = extensions(folder);
    own.draft_light();
    own.state().library = Arc::new(set(text));
    (own, compiled(2.))
}

/// What the set in use makes of the ground, on screen from then on.
fn load(own: &MapExtensions, ground: &World) -> World {
    let mut world = ground.clone();
    own.extend("hl2", "m", &mut world, &models());
    own.on_screen("m");
    world
}

/// What the set makes of it with its light from one bake.
fn in_one_go(text: &str, style: &str, ground: &World) -> World {
    let own = extensions(None);
    own.state().library = Arc::new(set(text).using(style).unwrap());
    load(&own, ground)
}

fn lit(own: &MapExtensions) -> bool {
    own.status().contains("light: finished")
}

fn versions(own: &MapExtensions) -> [u64; 2] {
    let shown = own.shown().unwrap();
    let all: [&dyn WorldExtension; 2] = [&*shown, own];
    all.map(|e| e.fingerprint("hl2", "m").unwrap())
}

const NIGHT: &str = r#", "styles": [{ "style": "night", "light": { "brightness": 0.2 }, "entities": [{
    "op": "add", "class": "light", "origin": [0, 90, 30],
    "keys": { "_light": "255 200 99 200", "_fifty_percent_distance": "60" } }],
    "brushes": [{ "op": "add", "min": [90, 90, 0], "max": [99, 99, 9], "material": "a/post" }] }]"#;

#[test]
fn the_finished_light_after_a_draft_is_that_of_one_bake() {
    for style in ["default", "night"] {
        let folder = Folder::new(&format!("draft-{style}"));
        let text = file(NIGHT);
        let (own, ground) = game(Some(&folder), &text);
        own.state().library = Arc::new(set(&text).using(style).unwrap());
        let whole = in_one_go(&text, style, &ground);
        let draft = load(&own, &ground);
        assert_ne!(light_of(&draft), light_of(&whole), "a draft");
        assert!(own.status().contains("light: a draft"), "{}", own.status());
        assert_eq!(own.bakes.made(), [0, 0], "nothing made of it is kept");
        assert!(folder.files().is_empty());
        let (bench, files) = (Bench::default(), 1 + usize::from(style == "night"));
        assert!(matches!(bench.ask(&own), Progress::UnderWay));
        assert!(own.status().contains("is under way"), "{}", own.status());
        // Asked again meanwhile, it is the same one.
        assert!(matches!(bench.ask(&own), Progress::UnderWay));
        assert_eq!(bench.work(), 1);
        assert_eq!(own.bakes.made(), [files; 2]);
        let Progress::Made(made) = bench.ask(&own) else {
            panic!("no light");
        };
        let [shown, now] = versions(&own);
        assert_eq!(shown, now);
        own.take_report();
        own.show_light(made);
        let [shown, now] = versions(&own);
        assert_ne!(shown, now, "another version");
        // What is on screen is still the draft, and what comes needs nothing that is kept.
        let again = own.shown().unwrap();
        let mut before = ground.clone();
        again.extend("hl2", "m", &mut before, &models());
        assert_eq!(format!("{before:?}"), format!("{draft:?}"));
        own.bakes.forget();
        let finished = load(&own, &ground);
        assert_eq!(format!("{finished:?}"), format!("{whole:?}"));
        assert_eq!(own.bakes.made(), [files; 2]);
        assert!(own.take_report().is_empty(), "told at the load");
        assert!(lit(&own) && matches!(bench.ask(&own), Progress::Nothing));
        let [shown, now] = versions(&own);
        assert_eq!(shown, now);
        // The next start has it at once.
        drop(own);
        let (own, _) = game(Some(&folder), &text);
        own.state().library = Arc::new(set(&text).using(style).unwrap());
        assert_eq!(light_of(&load(&own, &ground)), light_of(&whole));
        assert!(lit(&own));
    }
}

#[test]
fn only_a_run_that_goes_on_has_drafts() {
    let own = extensions(None);
    own.state().library = Arc::new(set(&file("")));
    load(&own, &compiled(2.));
    assert!(lit(&own));
    assert_eq!(own.bakes.made(), [1, 1]);
}

/// Another set on its way in, or another map, has no use for the bake that is under way.
#[test]
fn a_bake_for_something_else_stops_and_leaves_nothing() {
    let (own, ground) = game(None, &file(""));
    let bench = Bench::default();
    for elsewhere in [false, true] {
        load(&own, &ground);
        assert!(matches!(bench.ask(&own), Progress::UnderWay));
        if elsewhere {
            own.extend("hl2", "other", &mut ground.clone(), &models());
        } else {
            own.state().library = Arc::new(set(&file(NIGHT)));
            own.extend("hl2", "m", &mut ground.clone(), &models());
            own.state().library = Arc::new(set(&file("")));
        }
        assert_eq!(bench.work(), 1);
        load(&own, &ground);
        assert!(own.status().contains("light: a draft"), "nothing is kept");
    }
    // The same map loaded again waits for the same one.
    assert!(matches!(bench.ask(&own), Progress::UnderWay));
    load(&own, &ground);
    assert!(matches!(bench.ask(&own), Progress::UnderWay));
    assert_eq!(bench.work(), 1);
    assert!(matches!(bench.ask(&own), Progress::Made(_)));
}

/// Brushes painted on the running map change its set without another build.
#[test]
fn edits_on_the_running_map_start_its_bake_anew() {
    let (own, ground) = game(None, &file(""));
    let bench = Bench::default();
    load(&own, &ground);
    assert!(matches!(bench.ask(&own), Progress::UnderWay));
    let text = file("").replace("[60, 0, 40]", "[60, 0, 50]");
    let edited = Arc::new(set(&text));
    own.state().shown.as_mut().unwrap().library = edited.clone();
    own.state().library = edited;
    assert!(matches!(bench.ask(&own), Progress::UnderWay));
    assert_eq!(bench.work(), 2);
    let Progress::Made(made) = bench.ask(&own) else {
        panic!("no light");
    };
    own.show_light(made);
    let whole = in_one_go(&text, "default", &ground);
    assert_eq!(light_of(&load(&own, &ground)), light_of(&whole));
    // The next change needs little: it waits for its light.
    own.state().library = Arc::new(set(&file("")));
    load(&own, &ground);
    assert!(lit(&own));
}

/// Light for a set that is no longer in use is not shown, and light that the map has no place for
/// is not asked for again and again.
#[test]
fn light_that_does_not_fit_is_not_shown() {
    let (own, ground) = game(None, &file(""));
    let bench = Bench::default();
    let made = |own: &MapExtensions| {
        load(own, &ground);
        bench.ask(own);
        bench.work();
        let Progress::Made(made) = bench.ask(own) else {
            panic!("no light");
        };
        own.show_light(made);
    };
    made(&own);
    let more = file("").replace("[32, 32, 96]", "[32, 40, 96]");
    own.state().library = Arc::new(set(&more));
    let whole = in_one_go(&more, "default", &ground);
    assert_eq!(light_of(&load(&own, &ground)), light_of(&whole));
    let (own, _) = game(None, &file(""));
    made(&own);
    own.bakes.forget();
    let mut other = ground.clone();
    other.surfaces.push(other.surfaces[0].clone());
    load(&own, &other);
    assert!(matches!(bench.ask(&own), Progress::Nothing));
}

#[test]
fn a_bake_that_breaks_off_is_told() {
    let (own, ground) = game(None, &file(""));
    load(&own, &ground);
    let bench = Bench::default();
    bench.ask(&own);
    bench.0.take();
    assert!(matches!(bench.ask(&own), Progress::Failed(_)));
}
