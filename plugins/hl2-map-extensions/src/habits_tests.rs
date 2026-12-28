//! What the people of a map file get to do: the walks to a window and a switch, what begins them
//! and what stops them.

use crate::{DESCRIPTORS, MapExtensions};
use glam::Vec3;
use modkit_core::world_extension::WorldExtension;
use modkit_core::{Entity, World};
use serde_json::{Value, json};

/// A room with a window that opens, one that does not, a light switch, a push button and a TV
/// that is its own switch.
fn parse(habits: &Value) -> Result<MapExtensions, String> {
    let file = json!({ "game": "hl2", "map": "m",
        "circuits": { "hall": { "on": false }, "tv": {} },
        "habits": habits,
        "descriptors": [
            { "id": "sash", "use": "tilting", "width": 40, "height": 60 },
        ],
        "buildings": [{ "building_id": "b", "kit": "room.basic",
            "facades": [{ "facade_id": "f", "corner": [0, 0, 0], "facing": 0, "width": 256, "height": 128,
                "openings": [
                    { "opening": "sash", "x": 20, "y": 40, "to": "a" },
                    { "opening": "glass.window", "x": 120, "y": 40, "width": 40, "height": 40, "to": "a" }] }],
            "storeys": [{ "z": [0, 128], "rooms": [{ "room_id": "a", "min": [-316, 0], "max": [-16, 256],
                "wall_min_x": { "fixtures": [
                    { "fixture": "switch.wall", "x": 100, "y": 50, "controls": ["hall"] },
                    { "fixture": "button.wall", "x": 150, "y": 50, "controls": ["hall"] }] },
                "wall_min_y": { "fixtures": [{ "fixture": "armchair", "x": 150, "y": 0 }] },
                "wall_max_y": { "fixtures": [
                    { "fixture": "tv.plasma", "x": 100, "y": 30, "circuit": "tv", "controls": ["tv"], "switch": true }] }
            }] }] }] });
    MapExtensions::parse(DESCRIPTORS, &[&file.to_string()])
}

fn built(habits: &Value) -> World {
    let mut world = World::default();
    let extensions = parse(habits).unwrap();
    extensions
        .dark()
        .extend("hl2", "m", &mut world, &crate::NO_MODELS);
    world
}

fn named<'a>(world: &'a World, name: &str) -> &'a Entity {
    let mut all = world.entities.iter();
    all.find(|e| e.get("targetname") == Some(name))
        .unwrap_or_else(|| panic!("no {name}"))
}

fn outputs<'a>(e: &'a Entity, name: &str) -> Vec<&'a str> {
    let own = e.properties.iter().filter(|(k, _)| k == name);
    own.map(|(_, v)| v.as_str()).collect()
}

fn scripts(world: &World) -> Vec<&Entity> {
    let all = world.entities.iter();
    all.filter(|e| e.class() == "scripted_sequence").collect()
}

#[test]
fn a_resident_toggles_the_window_that_opens_from_the_floor_before_it() {
    let world = built(&json!({ "residents": ["ann"] }));
    let script = named(&world, "f_0_use0");
    assert_eq!(script.origin(), Vec3::new(-56., 40., 0.));
    // Toward the street, along +x.
    assert_eq!(script.get("angles"), Some("0 0 0"));
    assert_eq!(script.get("m_iszEntity"), Some("ann"));
    assert_eq!(script.get("spawnflags"), Some("4"));
    assert_eq!(outputs(script, "OnBeginSequence"), ["f_0,Toggle,,0.6,-1"]);
    let stop = outputs(script, "OnCancelFailedSequence");
    assert_eq!(stop, ["f_0_use0,CancelSequence,,0,-1"]);
    assert!(world.nav.points.contains(&script.origin()));
    let timer = named(&world, "b_habits0");
    assert_eq!(timer.get("LowerRandomBound"), Some("45"));
    // The fixed pane, the push button and the TV are nobody's habit.
    let pick = named(&world, "b_habits0_pick");
    let cases = pick
        .properties
        .iter()
        .filter(|(k, _)| k.starts_with("OnCase"));
    let cases: Vec<_> = cases.map(|(_, v)| v.as_str()).collect();
    let switch = "b_switch.wall_0_button_use0_go,Trigger,,0,-1";
    assert_eq!(cases, [switch, "f_0_use0_go,Trigger,,0,-1"]);
}

#[test]
fn whoever_comes_lights_the_dark_room_and_the_last_to_go_darkens_it() {
    let world = built(&json!({ "visitors": ["bob", "eve_*"] }));
    let switch = "b_switch.wall_0_button";
    // Two people, each to light and to darken; none at random.
    assert_eq!(scripts(&world).len(), 4);
    assert!(!world.entities.iter().any(|e| e.class() == "logic_timer"));
    let passes = named(&world, &format!("{switch}_passes1"));
    assert_eq!(passes.get("spawnflags"), Some("2"));
    let who = named(&world, passes.get("filtername").unwrap());
    assert_eq!(who.get("filtername"), Some("eve_*"));
    let walk = format!("{switch}_lights1_go,Trigger,,0,-1");
    assert_eq!(outputs(passes, "OnStartTouch"), [walk]);
    // Only who left last turns back, and only once the room is empty.
    let left = format!("{switch}_left1");
    let leaves = format!("{left},Trigger,,0.1,-1");
    assert_eq!(outputs(passes, "OnEndTouch"), [leaves]);
    let left = named(&world, &left);
    assert_eq!(left.get("StartDisabled"), Some("1"));
    let next = format!("{switch}_alone1,Trigger,,0,-1");
    assert_eq!(outputs(left, "OnTrigger"), [next]);
    // Nor just after the player: they go together.
    let alone = named(&world, &format!("{switch}_alone1"));
    assert_eq!(alone.get("StartDisabled"), Some("0"));
    let back = format!("{switch}_darkens1_go,Trigger,,0,-1");
    assert_eq!(outputs(alone, "OnTrigger"), [back]);
    // The player keeps the light on, and stops who is on the way to put it out.
    let vacant = named(&world, &format!("{switch}_vacant"));
    assert_eq!(vacant.get("spawnflags"), Some("3"));
    let empty = format!("{switch}_left*,Enable,,0,-1");
    assert_eq!(outputs(vacant, "OnEndTouchAll"), [empty]);
    let player = named(&world, &format!("{switch}_player"));
    assert_eq!(player.get("spawnflags"), Some("1"));
    let mut stops = [0, 1]
        .map(|n| format!("{switch}_darkens{n},CancelSequence,,0,-1"))
        .to_vec();
    stops.push(format!("{switch}_alone*,Disable,,0,-1"));
    assert_eq!(outputs(player, "OnStartTouch"), stops);
    let later = format!("{switch}_alone*,Enable,,10,-1");
    assert_eq!(outputs(player, "OnEndTouch"), [later]);
    // The hall starts dark, and its relays turn what acts in the dark and in the light.
    for (to, disabled, lit) in [("lights", "0", false), ("darkens", "1", true)] {
        for name in [format!("{switch}_{to}0_go"), format!("{switch}_{to}_press")] {
            assert_eq!(named(&world, &name).get("StartDisabled"), Some(disabled));
            for on in [true, false] {
                let relay = named(&world, if on { "hall_on" } else { "hall_off" });
                let input = if on == lit { "Enable" } else { "Disable" };
                let output = format!("{name},{input},,0,-1");
                assert!(outputs(relay, "OnTrigger").contains(&output.as_str()));
            }
        }
    }
}

/// Whoever sits is not taken off their seat for a window, and is asked again after.
#[test]
fn a_seated_resident_is_left_alone_until_they_stand() {
    let world = built(&json!({ "residents": ["ann", "ben"] }));
    let seats = world.entities.iter();
    let seats: Vec<_> = seats.filter(|e| e.class() == "info_node_hint").collect();
    assert_eq!(seats.len(), 1);
    for (output, moment, input) in [
        ("OnNPCStartedUsing", "sits", "Disable"),
        ("OnNPCStoppedUsing", "rises", "Enable"),
    ] {
        let asks = format!("habits_{moment}*,TestActivator,,0,-1");
        assert_eq!(outputs(seats[0], output), [asks]);
        for (n, who) in ["ann", "ben"].into_iter().enumerate() {
            let filter = named(&world, &format!("habits_{moment}{n}"));
            assert_eq!(filter.get("filtername"), Some(who));
            let errands = ["b_switch.wall_0_button", "f_0"];
            let errands = errands.map(|thing| format!("{thing}_use{n}_go,{input},,0,-1"));
            let mut sent = outputs(filter, "OnPass");
            sent.sort_unstable();
            assert_eq!(sent, errands);
        }
    }
}

#[test]
fn a_file_without_habits_has_none_of_it() {
    let world = built(&json!({}));
    assert!(scripts(&world).is_empty());
    let kept = |k: &str| k == "_mark" || k == "_while";
    let mut all = world.entities.iter().flat_map(|e| &e.properties);
    assert!(!all.any(|(k, _)| kept(k)));
}

#[test]
fn a_wrong_habit_is_refused() {
    for (habits, says) in [
        (json!({ "residents": [""] }), "no name"),
        (
            json!({ "residents": ["ann"], "visitors": ["ann"] }),
            "twice",
        ),
        (json!({ "every": [60, 30] }), "no span"),
        (json!({ "every": [0, 30] }), "no span"),
        (json!({ "guests": [] }), "guests"),
    ] {
        let error = parse(&habits).err().unwrap();
        assert!(error.contains(says), "{error}");
    }
}

/// A turned building with switches over a tile and over the floor.
fn turned(fixtures: &Value) -> World {
    extended(fixtures, &json!([1000, 0, 90]), 1)
}

/// The room `a` of the building `b` with a tile or bench as high as `top` in its corner.
fn extended(fixtures: &Value, pose: &Value, top: i32) -> World {
    let file = json!({ "game": "hl2", "map": "m", "circuits": { "hall": {} },
        "habits": { "residents": ["ann"] },
        "descriptors": [{ "id": "tile", "kind": "fixture", "parts": [
            { "min": [0, 0, -1], "max": [60, 200, top], "material": "tile" }] }],
        "buildings": [{ "building_id": "b", "kit": "room.basic", "pose": pose,
            "storeys": [{ "z": [0, 184], "rooms": [{ "room_id": "a", "min": [16, -200], "max": [300, 0],
                "floor": { "fixtures": [{ "fixture": "tile", "x": 0, "y": 0 }] },
                "wall_min_y": { "fixtures": fixtures } }] }] }] });
    let extensions = MapExtensions::parse(DESCRIPTORS, &[&file.to_string()]).unwrap();
    let mut world = World::default();
    extensions
        .dark()
        .extend("hl2", "m", &mut world, &crate::NO_MODELS);
    world
}

#[test]
fn people_stand_on_the_tile_before_a_switch_and_turn_with_the_building() {
    let switch =
        |x: f32| json!({ "fixture": "switch.wall", "x": x, "y": 48, "controls": ["hall"] });
    let world = turned(&json!([switch(254.), switch(100.)]));
    // Along +y of the map: the wall's x counts from the room's max, its way out is -x.
    for (n, at) in [(0, [172., 46., 1.]), (1, [172., 200., 0.])] {
        let script = named(&world, &format!("b_switch.wall_{}_button_use0", n + 1));
        let origin = script.origin();
        assert!(
            origin.abs_diff_eq(Vec3::from(at) + Vec3::X * 1000., 0.01),
            "{origin}"
        );
    }
    let room = named(&world, "b_switch.wall_1_button_vacant");
    assert!(room.origin().abs_diff_eq(Vec3::new(1100., 158., 92.), 0.01));
}

/// A script that put its actor half into a bench would leave them stuck there.
#[test]
fn people_stand_beside_a_bench_under_the_switch() {
    let switch =
        |x: f32| json!({ "fixture": "switch.wall", "x": x, "y": 48, "controls": ["hall"] });
    let world = extended(&json!([switch(222.), switch(150.)]), &json!(null), 16);
    // The bench ends at the map's x 76, the switches are at 78 and at 150.
    let at = |n| named(&world, &format!("b_switch.wall_{n}_button_use0")).origin();
    assert!(at(1).x >= 76. + 13., "{}", at(1));
    assert_eq!(at(1).z, 0.);
    assert!(
        at(2).abs_diff_eq(Vec3::new(150., -172., 0.), 0.01),
        "{}",
        at(2)
    );
}

#[test]
fn a_switch_left_to_the_player_is_nobodys_habit() {
    let world = turned(
        &json!([{ "fixture": "switch.wall", "x": 100, "y": 48, "controls": ["hall"],
        "switch": { "habits": false } }]),
    );
    assert!(scripts(&world).is_empty());
    assert!(world.entities.iter().any(|e| e.class() == "func_button"));
}

/// More things than one `logic_case` holds: each comes as often as with one timer.
#[test]
fn many_things_share_the_time_between_two_uses() {
    let all: Vec<_> = (0..20)
        .map(|n| json!({ "fixture": "switch.wall", "x": 20 + n * 10, "y": 48, "controls": ["hall"] }))
        .collect();
    let world = turned(&json!(all));
    for (timer, least) in [
        ("b_habits0", 45. * 20. / 16.),
        ("b_habits1", 45. * 20. / 4.),
    ] {
        let own = named(&world, timer).get("LowerRandomBound").unwrap();
        assert_eq!(own.parse::<f32>().unwrap(), least);
    }
}
