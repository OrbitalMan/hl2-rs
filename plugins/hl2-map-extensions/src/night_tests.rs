//! How long the installed station takes to build with its light, by style and by what is edited.

use crate::station_tests::{STATION, installed_files, installed_station};
use crate::{DESCRIPTORS, Library, MAPS, MapExtensions, styles::DEFAULT};
use modkit_core::{World, world_extension::WorldExtension};
use std::time::Instant;

/// One edit of the station's file each: what it is, a text of the file and what takes its place.
pub(crate) const EDITS: [(&str, &str, &str); 6] = [
    (
        "a turned NPC",
        r#""npc_barney", "origin": [-1040, -1296, 66], "angles": [0, 180, 0]"#,
        r#""npc_barney", "origin": [-1040, -1296, 66], "angles": [0, 90, 0]"#,
    ),
    (
        "a moved heater",
        r#""fixture": "heater", "x": 111"#,
        r#""fixture": "heater", "x": 121"#,
    ),
    (
        "a moved lamp of a circuit",
        r#""fixture": "lamp.wall.cage", "x": 182"#,
        r#""fixture": "lamp.wall.cage", "x": 172"#,
    ),
    (
        "a wider column in the pool",
        r#""min": [-3222, -946, -176]"#,
        r#""min": [-3226, -946, -176]"#,
    ),
    (
        "a moved lamp of the night",
        r#""origin": [-1279.5, -1569.7, 110]"#,
        r#""origin": [-1279.5, -1569.7, 120]"#,
    ),
    (
        "the circuit's lamp again",
        r#""fixture": "lamp.wall.cage", "x": 182"#,
        r#""fixture": "lamp.wall.cage", "x": 162"#,
    ),
];

/// A map file's text with one of `EDITS` made.
pub(crate) fn edit(text: &str, (_, from, to): (&str, &str, &str)) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from}");
    text.replace(from, to)
}

pub(crate) fn build(extensions: &MapExtensions, text: &str, style: &str) -> World {
    let library = Library::parse(DESCRIPTORS, &[text]).unwrap();
    extensions.state().library = std::sync::Arc::new(library.using(style).unwrap());
    let mut world = installed_station().clone();
    extensions.extend("hl2", STATION, &mut world, installed_files());
    world
}

fn told(what: &str, build: impl FnOnce() -> World) -> World {
    let start = Instant::now();
    let world = build();
    let took = start.elapsed().as_secs_f64() * 1000.;
    eprintln!("{what}: {took:.0} ms");
    world
}

/// Another run of the game comes to the same keys, whatever order its maps and sets of things have.
#[test]
#[ignore = "needs the owned installation"]
fn owned_station_light_is_read_by_another_process() {
    const FOLDER: &str = "HL2_MAP_EXT_TEST_LIGHT";
    let extensions = || MapExtensions::of(Library::parse(DESCRIPTORS, MAPS).unwrap());
    let both = |folder: std::path::PathBuf| {
        let extensions = extensions();
        extensions.keep_light_in(folder);
        for style in [DEFAULT, "night"] {
            build(&extensions, MAPS[0], style);
        }
        extensions.bakes.made()
    };
    if let Some(folder) = std::env::var_os(FOLDER) {
        both(folder.into());
        return;
    }
    let folder = std::env::temp_dir().join(format!("hl2-map-ext-other-{}", std::process::id()));
    let other = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "owned_station_light_is_read_by_another_process",
            "--ignored",
        ])
        .env(FOLDER, &folder)
        .output()
        .unwrap();
    assert!(other.status.success(), "{other:?}");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 4);
    let made = both(folder.clone());
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(made, [0, 0]);
}

/// Prints the time of the default and of the night with nothing kept, with the light in memory and
/// with it on disk, then of each edit in both styles:
/// `cargo test --release -p hl2-map-extensions times_of_the_styles -- --ignored --nocapture`.
#[test]
#[ignore = "needs the owned installation; prints times"]
fn owned_station_times_of_the_styles() {
    let folder = std::env::temp_dir().join(format!("hl2-map-ext-times-{}", std::process::id()));
    let own = || {
        let extensions = MapExtensions::of(Library::parse(DESCRIPTORS, MAPS).unwrap());
        extensions.keep_light_in(folder.clone());
        extensions
    };
    installed_station();
    let extensions = own();
    for what in ["nothing kept", "in memory"] {
        for style in [DEFAULT, "night"] {
            told(&format!("{style}, {what}"), || {
                build(&extensions, MAPS[0], style)
            });
        }
    }
    drop(extensions);
    for file in std::fs::read_dir(&folder).unwrap().flatten() {
        eprintln!(
            "{:?}: {} KB",
            file.file_name(),
            file.metadata().unwrap().len() / 1024
        );
    }
    let extensions = own();
    for style in [DEFAULT, "night"] {
        told(&format!("{style}, on disk"), || {
            build(&own(), MAPS[0], style)
        });
    }
    for change in EDITS {
        for style in [DEFAULT, "night"] {
            build(&extensions, MAPS[0], style);
            let text = edit(MAPS[0], change);
            told(&format!("{style}, {}", change.0), || {
                build(&extensions, &text, style)
            });
        }
    }
    eprintln!(
        "looks in memory: {} KB",
        extensions.bakes.looks_size() / 1024
    );
    drop(extensions);
    std::fs::remove_dir_all(folder).unwrap();
}
