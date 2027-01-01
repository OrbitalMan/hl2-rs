//! How long the installed station takes to build with its light, by style.

use crate::station_tests::{STATION, installed_files, installed_station};
use crate::{DESCRIPTORS, Library, MAPS, MapExtensions, styles::DEFAULT};
use modkit_core::{World, world_extension::WorldExtension};
use std::time::Instant;

/// Prints the time of the default, of the first night after it, and of both again with the light
/// kept: `cargo test --release -p hl2-map-extensions times_of_the_styles -- --ignored --nocapture`.
#[test]
#[ignore = "needs the owned installation; prints times"]
fn owned_station_times_of_the_styles() {
    let installed = installed_station();
    let extensions = MapExtensions::of(Library::parse(DESCRIPTORS, MAPS).unwrap());
    let build = |style: &str| -> World {
        let library = Library::clone(&extensions.current());
        extensions.state().library = std::sync::Arc::new(library.using(style).unwrap());
        let mut world = installed.clone();
        let start = Instant::now();
        extensions.extend("hl2", STATION, &mut world, installed_files());
        eprintln!("{style}: {:.0} ms", start.elapsed().as_secs_f64() * 1000.);
        world
    };
    for style in [DEFAULT, "night", DEFAULT, "night"] {
        build(style);
    }
}
