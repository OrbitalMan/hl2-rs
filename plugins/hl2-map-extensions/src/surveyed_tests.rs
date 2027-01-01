//! Facades taken from the template of their map (`surveyed`), and what is refused on a map that
//! has one.

use crate::survey::store::{self, Measured, Surveys};
use crate::survey::{Building, Facade, Found, Survey};
use crate::{DESCRIPTORS, Library};

/// A wall along y that looks to +x, and one turned by 30 degrees with a bend, each with a window.
fn survey() -> Survey {
    let facade = |id: &str, profile: &[[f32; 2]]| Facade {
        facade_id: id.into(),
        corner: [0., 0., 0.],
        width: 400.,
        height: 300.,
        profile: profile.to_vec(),
        openings: vec![
            Found {
                certain: true,
                ..Found::at("window", [103., 102.5, 34., 97.5], "glass".into())
            },
            Found {
                certain: false,
                ..Found::at("door", [200., 0., 44., 100.], "a patch".into())
            },
        ],
        ..Default::default()
    };
    let building = |id: &str, pose, facade| Building {
        building_id: id.into(),
        pose,
        facades: vec![facade],
        ..Default::default()
    };
    Survey {
        map: "m".into(),
        buildings: vec![
            building("b_flat", None, facade("flat", &[])),
            building(
                "b_bent",
                Some([1000., 0., 30.]),
                facade("bent", &[[0., 20.], [80., 0.], [300., 0.], [400., 30.]]),
            ),
        ],
        ..Default::default()
    }
}

/// A file with one facade with these keys, and a room behind it.
fn file(building: &str, facade: &str) -> String {
    format!(
        r#"{{ "game": "hl2", "map": "m", "buildings": [{{ "building_id": "b", "kit": "room.basic", {building}
            "facades": [{{ "facade_id": "f", {facade} }}],
            "storeys": [{{ "z": [0, 250], "rooms": [{{ "room_id": "r", "min": [-216, 8], "max": [-16, 392] }}] }}] }}] }}"#
    )
}

fn read(building: &str, facade: &str) -> Result<Library, String> {
    let surveys = Surveys::just(survey(), "hl2");
    Library::parse_on(surveys, DESCRIPTORS, &[&file(building, facade)])
}

fn refused(facade: &str) -> String {
    let refused = read("", facade).err();
    refused.unwrap_or_else(|| panic!("taken: {facade}"))
}

const WINDOW: &str = r#""openings": [{ "opening": "window.tilting.station", "template": "window_103_103", "to": "r" }]"#;

#[test]
fn a_facade_and_its_openings_come_from_the_template() {
    let library = read("", &format!(r#""template": "b_flat/flat", {WINDOW}"#)).unwrap();
    let facade = &library.maps[0].buildings[0].facades[0];
    assert_eq!((facade.corner, facade.facing), ([0.; 3], 0.));
    assert_eq!((facade.width, facade.height), (400., 300.));
    let own = &facade.openings[0];
    // Its frame goes around the glass.
    assert_eq!((own.x, own.y), (100., Some(100.)));
    assert_eq!((own.width, own.height), (Some(40.), Some(103.5)));

    let door = r#""template": "b_flat/flat", "openings": [{ "opening": "door.hinged",
        "template": "window_103_103", "y": 0, "width": 48, "height": 108, "to": "r" }]"#;
    let library = read("", door).unwrap();
    let own = &library.maps[0].buildings[0].facades[0].openings[0];
    assert_eq!((own.x, own.y, own.width), (96., Some(0.), Some(48.)));
}

/// A building may be turned another way than the template has it: its facade keeps to the wall.
#[test]
fn a_bent_wall_is_the_same_from_a_building_turned_otherwise() {
    let taken = |pose: &str| {
        let text = format!(r#""template": "b_bent/bent", {WINDOW}"#);
        // Only the numbers of the facade count here: the room is elsewhere.
        let pose = format!(r#""pose": {pose},"#);
        let text = file(&pose, &text).replace(r#""to": "r" "#, "");
        let mut map: crate::format::MapExtension = crate::json::parse(&text).unwrap();
        let catalog = crate::Catalog {
            surveys: Surveys::just(survey(), "hl2"),
            ..crate::Catalog::parse(DESCRIPTORS).unwrap()
        };
        map.settle(&catalog).unwrap();
        let (b, f) = (&map.buildings[0], &map.buildings[0].facades[0]);
        let [x, y, turn] = b.pose.unwrap();
        let out = glam::Vec2::from_angle((turn + f.facing).to_radians());
        let origin = glam::Vec2::from_angle(turn.to_radians())
            .rotate(glam::Vec2::new(f.corner[0], f.corner[1]))
            + glam::Vec2::new(x, y);
        let place = |[x, inset]: [f32; 2]| origin + out.perp() * x - out * inset;
        f.profile.iter().copied().map(place).collect::<Vec<_>>()
    };
    let (own, turned) = (taken("[1000, 0, 30]"), taken("[700, 50, 38]"));
    assert_eq!(own.len(), 4);
    for (a, b) in own.iter().zip(&turned) {
        assert!(a.distance(*b) < 0.01, "{a} {b}");
    }
}

#[test]
fn a_flat_wall_needs_a_building_turned_as_much() {
    let text = format!(r#""template": "b_flat/flat", {WINDOW}"#);
    let error = read(r#""pose": [0, 0, 20],"#, &text).err().unwrap();
    assert!(error.contains("give that the \"pose\""), "{error}");
}

/// On a map with a template its walls come from that alone.
#[test]
fn numbers_of_its_own_are_refused() {
    let own = r#""corner": [0, 0, 0], "facing": 0, "width": 128, "height": 200"#;
    let error = refused(own);
    assert!(error.contains(r#""template": "b_flat/flat""#), "{error}");
    let error = refused(&own.replace("[0, 0, 0]", "[90, 0, 0]"));
    assert!(error.contains("map_ext wall"), "{error}");
    for (key, says) in [
        (r#""template": "b_flat/flat", "width": 128"#, "leave out"),
        (r#""template": "flat""#, "building_id/facade_id"),
        (r#""template": "b_flat/none""#, "no facade b_flat/none"),
        (r#""height": 128"#, "needs a template"),
    ] {
        let error = refused(key);
        assert!(error.contains(says), "{key}: {error}");
    }
    for (opening, says) in [
        (r#""template": "window_103_103", "x": 100"#, "leave it out"),
        (r#""x": 110, "y": 90"#, r#""template": "window_103_103""#),
        (r#""template": "door_200_0""#, "only likely"),
        (
            r#""template": "window_1_1""#,
            "it has: window_103_103, door_200_0",
        ),
        (r#""y": 4"#, "no x"),
    ] {
        let error = refused(&format!(
            r#""template": "b_flat/flat", "openings": [{{ "opening": "door.hinged", {opening}, "to": "r" }}]"#
        ));
        assert!(
            error.contains("facades/f") && error.contains(says),
            "{opening}: {error}"
        );
    }
}

/// What a style of a file builds keeps to the same rule.
#[test]
fn a_style_takes_its_walls_from_the_template_too() {
    let style = |facade: &str| {
        let whole: serde_json::Value = serde_json::from_str(&file("", facade)).unwrap();
        let text = serde_json::json!({ "game": "hl2", "map": "m",
            "styles": [{ "style": "night", "buildings": whole["buildings"] }] });
        let surveys = Surveys::just(survey(), "hl2");
        Library::parse_on(surveys, DESCRIPTORS, &[&text.to_string()]).err()
    };
    assert_eq!(
        style(&format!(r#""template": "b_flat/flat", {WINDOW}"#)),
        None
    );
    let own = r#""corner": [0, 0, 0], "facing": 0, "width": 128, "height": 200"#;
    let error = style(own).unwrap();
    assert!(error.contains(r#""template": "b_flat/flat""#), "{error}");
}

/// A wall the file builds is named by its room, which has to be there.
#[test]
fn a_wall_of_a_room_stands_on_that_wall() {
    let wall = |room: &str, y: f32| {
        format!(
            r#""wall_of": "{room}", "corner": [-216, {y}, 0], "facing": 270, "width": 200, "height": 128"#
        )
    };
    read("", &wall("r", 392.)).unwrap();
    read("", &wall("b/r", 392.3)).unwrap();
    assert!(refused(&wall("r", 380.)).contains("12 away"));
    assert!(refused(&wall("other", 392.)).contains("no room other"));
}

/// A map without a template takes numbers as ever, and says so if one is named.
#[test]
fn a_map_without_a_template_takes_numbers() {
    let parse = |facade: &str| Library::parse(DESCRIPTORS, &[&file("", facade)]);
    parse(r#""corner": [0, 0, 0], "facing": 0, "width": 128, "height": 200"#).unwrap();
    let error = parse(r#""template": "b_flat/flat""#).err().unwrap();
    assert!(error.contains("has none yet"), "{error}");
}

/// What is looked at or measured is kept beside the survey and read with it.
#[test]
fn what_is_recorded_comes_with_the_survey() {
    let root = crate::live_tests::folder("measured", &[], &[]);
    let place = (root.as_path(), "hl2", "m");
    let say = |line: &str| {
        let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
        store::record(place, &survey(), &words)
    };
    say("confirm flat door_200_0").unwrap();
    say("add b_flat/flat window 300,40,20,30 arched").unwrap();
    // Measured better, it is still the one that map files name.
    say("add flat window 105,104,34,97").unwrap();
    say("note flat a pipe stands behind it").unwrap();
    say("note flat a pipe stands behind it").unwrap();
    for wrong in [
        "confirm flat door_1_1",
        "confirm none door_200_0",
        "add flat window 390,40,20,30",
        "add flat hole 1,1,20,30",
        "note flat",
    ] {
        assert!(say(wrong).is_err(), "{wrong}");
    }
    let wall = Building {
        building_id: "b_new".into(),
        facades: vec![Facade {
            facade_id: "new".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    store::record_wall(place, wall).unwrap();
    let all = survey().with(Measured::of(&root, "hl2", "m").unwrap());
    let flat = all.facade("flat").unwrap().1;
    assert!(flat.opening("door_200_0").unwrap().certain);
    assert!(flat.opening("window_300_40").unwrap().arched);
    let better = flat.opening("window_103_103").unwrap();
    assert_eq!((better.x, better.y, better.height), (105., 104., 97.));
    assert_eq!(flat.openings.len(), 3, "{:?}", flat.openings);
    assert_eq!(flat.notes, ["a pipe stands behind it"]);
    assert!(all.facade("b_new/new").is_ok());
    // A survey made again without that wall says what it lost.
    let less = Survey {
        map: "m".into(),
        ..Default::default()
    };
    let less = less.with(Measured::of(&root, "hl2", "m").unwrap());
    assert_eq!(less.notes.len(), 1, "{:?}", less.notes);
    std::fs::remove_dir_all(root).unwrap();
}

/// Whatever files a folder has, lacks or has broken, the corrections built in or kept there
/// are in what is read, and stay when something is written.
#[test]
fn corrections_outlive_every_mix_of_files() {
    let (game, map) = ("hl2", "d1_trainstation_02");
    // Corrected by hand: the generator says 330.
    let corrected = |root: &std::path::Path, step: &str| {
        let folder = root.join(store::KEPT);
        let raw = store::generated(&folder, game, map).unwrap().unwrap();
        let at = |s: &Survey| {
            let found = s.facade("east_-3072_-928_0").unwrap().1;
            found.opening("window_63_330").unwrap().y
        };
        assert_eq!(at(&raw), 330., "{step}: the generator's own");
        let both = raw.with(Measured::of(&folder, game, map).unwrap());
        assert_eq!(at(&both), 330.25, "{step}");
        let loaded = Surveys::beside(root).of(game, map).unwrap().unwrap();
        assert!(
            *loaded == both,
            "{step}: the loader and the commands differ"
        );
        both
    };
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let repository = corrected(here, "both files");
    let built_in = Surveys::default().of(game, map).unwrap().unwrap();
    assert!(*built_in == repository);

    for (made, own) in [(false, false), (true, false), (false, true), (true, true)] {
        let step = format!("generated {made}, measured {own}");
        let root = crate::live_tests::folder(&format!("mix-{made}-{own}"), &[], &[]);
        let folder = root.join(store::KEPT);
        let generated = store::file(&folder, game, map);
        let measured = generated.with_extension("measured.json");
        std::fs::create_dir_all(generated.parent().unwrap()).unwrap();
        for (there, file) in [(made, &generated), (own, &measured)] {
            if there {
                let from = here.join(store::KEPT).join(game);
                std::fs::copy(from.join(file.file_name().unwrap()), file).unwrap();
            }
        }
        let survey = corrected(&root, &step);
        let words = ["note", "east_-3072_-928_0", "looked", "at"].map(str::to_owned);
        store::record((&folder, game, map), &survey, &words).unwrap();
        let after = corrected(&root, &format!("{step}, then noted"));
        assert_eq!(after.facade("east_-3072_-928_0").unwrap().1.notes.len(), 1);

        // A broken file is told of and left as it is.
        for broken in [&b"{ \"walls\": ["[..], &[0xff, 0xfe]] {
            std::fs::write(&measured, broken).unwrap();
            assert!(store::record((&folder, game, map), &survey, &words).is_err());
            assert!(Surveys::beside(&root).of(game, map).is_err(), "{step}");
            assert_eq!(std::fs::read(&measured).unwrap(), broken);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// The generator may come to find a corrected opening elsewhere, under another id.
#[test]
fn a_correction_replaces_what_the_generator_finds_there_later() {
    let text = r#"{ "openings": [{ "facade": "flat", "id": "window_99_103", "what": "window",
        "x": 100, "y": 103, "width": 34, "height": 97, "from": "by hand", "certain": true }] }"#;
    let all = survey().with(serde_json::from_str(text).unwrap());
    let flat = all.facade("flat").unwrap().1;
    let ids: Vec<&str> = flat.openings.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["door_200_0", "window_99_103"]);
}
