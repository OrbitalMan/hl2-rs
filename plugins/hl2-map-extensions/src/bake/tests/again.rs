//! An edited file keeps what the edit does not reach, and has the light of a fresh bake.

use super::doors::rooms;
use super::*;
use crate::again_tests::apart;
use crate::styles::DEFAULT;
use crate::{DESCRIPTORS, Library, MapExtensions};
use modkit_core::lighting::{AmbientSample, LightLeaf};
use serde_json::{Value, json};

pub(super) fn cube(x: f32, y: f32) -> Value {
    json!({ "op": "add", "min": [x, y, 8], "max": [x + 32., y + 32., 40], "material": "a/box" })
}

/// A lamp that is half as bright at `half` and dark at `none`.
pub(super) fn light(at: [f32; 3], strength: u32, [half, none]: [f32; 2]) -> Value {
    json!({ "op": "add", "class": "light", "origin": at, "keys": {
        "_light": format!("255 255 255 {strength}"), "_fifty_percent_distance": half.to_string(),
        "_zero_percent_distance": none.to_string() } })
}

/// Two rooms with a door between them on open ground of the map, a circuit's lamp in the first
/// and a plain one in the second.
pub(super) fn two_rooms() -> Value {
    let lamp = json!([{ "fixture": "lamp.ceiling.dome" }]);
    let switched = json!([{ "fixture": "lamp.ceiling.dome", "circuit": "hall" }]);
    rooms(&[switched, lamp], json!({ "hall": { "on": true } }))
}

/// Ground of the map in tiles of 128 from -1024 to 1024.
pub(super) fn ground() -> World {
    ground_with(None)
}

/// The same with the light of a lamp of the map.
fn ground_with(lamp: Option<WorldLight>) -> World {
    let mut world = open_ground(2., 0.2);
    let lighting = Arc::make_mut(world.lighting.as_mut().unwrap());
    lighting.lights.extend(lamp);
    world.surfaces.clear();
    for n in 0..256 {
        let min = Vec2::new((n % 16) as f32, (n / 16) as f32) * 128. - 1024.;
        let max = min + 128.;
        let tile = quad("a/floor", UP, 0., Rect { min, max }, 64.);
        world.surfaces.push(tile);
    }
    bake(&mut world);
    // The map's light samples, a row of them across it.
    let lighting = Arc::make_mut(world.lighting.as_mut().unwrap());
    for n in 0..8 {
        let min = Vec3::new(n as f32 * 256. - 1024., -256., 30.);
        lighting.leaves.push(LightLeaf {
            contents: 0,
            flags: 0,
            mins: min,
            maxs: min + 20.,
            ambient_count: 1,
            ambient_first: n,
            sky_faces: Vec::new(),
            brushes: Vec::new(),
        });
        lighting.ambient.push(AmbientSample {
            cube: [Vec3::ONE; 6],
            position: [128; 3],
        });
    }
    world
}

/// What an edit is, where in the file, what is there then, and the most of all texels of new
/// faces and of the map's faces that may be looked at again.
struct Edit(&'static str, &'static str, Value, (f32, f32));

/// Edits the last of some files step by step, each time with a bake that keeps what it can and
/// with one that has nothing. A change too small for the eye in what new faces hand on is not
/// followed (`again::NOISE`).
fn follow(mut files: Vec<Value>, style: &str, ground: &World, edits: Vec<Edit>) -> World {
    let extensions = || MapExtensions::parse(DESCRIPTORS, &[]).unwrap();
    let build = |extensions: &MapExtensions, files: &[Value]| {
        let texts: Vec<String> = files.iter().map(Value::to_string).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let library = Library::parse(DESCRIPTORS, &texts).unwrap();
        extensions.state().library = Arc::new(library.using(style).unwrap());
        let mut world = ground.clone();
        extensions.extend("hl2", "m", &mut world, &models());
        world
    };
    let kept = extensions();
    let mut before = build(&kept, &files);
    for Edit(what, place, value, (texels, faces)) in edits {
        set(files.last_mut().unwrap(), place, value);
        let after = build(&kept, &files);
        let [looked, lit] = kept.bakes.anew();
        let (most, place) = apart(&after, &build(&extensions(), &files));
        assert!(most < 0.001, "{what}: {most} at {place}");
        assert!(
            apart(&after, &before).0 > 0.001,
            "{what}: no light shows it"
        );
        for (of, (anew, all), share) in [("texels", looked, texels), ("faces", lit, faces)] {
            let most = all as f32 * share;
            assert!(anew as f32 <= most, "{what}: {anew} of {all} {of}");
        }
        before = after;
    }
    before
}

/// Puts a value in a file, with the key if there is none.
pub(super) fn set(file: &mut Value, place: &str, value: Value) {
    let (object, key) = place.rsplit_once('/').unwrap();
    let object = file
        .pointer_mut(object)
        .unwrap_or_else(|| panic!("{place}"));
    match (key.parse::<usize>(), object) {
        (Ok(n), Value::Array(all)) if n == all.len() => all.push(value),
        (Ok(n), Value::Array(all)) => all[n] = value,
        (_, object) => object[key] = value,
    }
}

const ALL: (f32, f32) = (1., 1.);

fn unseen(min: [f32; 3], max: [f32; 3]) -> Value {
    json!({ "op": "add", "min": min, "max": max, "material": "tools/toolsnodraw" })
}

/// A lamp of the map, whose light is on its page, behind a box of the file that is far from what
/// it shades there: lamps come and go in the shadow.
#[test]
fn a_far_shadow_of_a_lamp_of_the_map_stays_as_lamps_come_and_go() {
    let world = ground_with(Some(WorldLight {
        origin: Vec3::new(-980., 0., 200.),
        attenuation: [1., 0., 0.],
        ..recorded(EmitType::Point, Vec3::ZERO, 8.)
    }));
    let file = json!({ "game": "hl2", "map": "m",
        "brushes": [unseen([-900., -100., 100.], [-890., 100., 260.]), cube(340., 4.)] });
    let lamp = |x: f32| light([x, 20., 40.], 900, [60., 150.]);
    let edits = vec![
        Edit("a lamp", "/entities", json!([lamp(300.)]), ALL),
        Edit("moved", "/entities/0/origin/0", json!(420.), ALL),
        Edit("put out", "/entities/0/keys/_light", json!("0 0 0 0"), ALL),
    ];
    let world = follow(vec![file], DEFAULT, &world, edits);
    let p = Vec2::new(300., 20.);
    let tile = world.surfaces.iter().rfind(|s| {
        let on = |v: &modkit_core::Vertex| (v.position.truncate() - p).abs().max_element() < 128.;
        s.material == "a/floor" && s.vertices.iter().all(on)
    });
    let light = at(&world, tile.unwrap(), p)[0];
    assert!((light - 2.2).abs() < 0.05, "with no lamp near: {light}");
}

/// The edge of a spot's cone goes through texels at the edges of faces.
#[test]
fn a_spot_at_the_edge_of_faces_lights_them_as_a_fresh_bake_does() {
    let spot = |x: f32| {
        json!({ "op": "add", "class": "light_spot", "origin": [x, 3., 90.], "angles": [90, 0, 0],
            "keys": { "_light": "255 255 255 600", "_inner_cone": "30", "_cone": "31",
            "_fifty_percent_distance": "300", "_zero_percent_distance": "900" } })
    };
    let file = json!({ "game": "hl2", "map": "m", "entities": [spot(0.)],
        "brushes": [cube(900., 900.)] });
    let edits = (1..9).map(|n| {
        let to = json!(n as f32 * 9.);
        Edit("a spot", "/entities/0/origin/0", to, ALL)
    });
    follow(vec![file], DEFAULT, &ground(), edits.collect());
}

#[test]
fn an_edited_file_has_the_light_of_a_fresh_bake() {
    let near = [60., 200.];
    let mut file = two_rooms();
    file["entities"] = json!([
        light([-200., -200., 60.], 200, near),
        light([900., 200., 60.], 200, near),
    ]);
    file["brushes"] = json!([cube(-240., -260.), cube(860., 100.), cube(400., 40.)]);
    let edits = vec![
        Edit("a lamp", "/entities/0/origin/0", json!(-180.), (0., 0.5)),
        Edit("a box", "/brushes/0/max/2", json!(56.), (0.05, 0.55)),
        Edit(
            "a box in a room",
            "/brushes/2/min/0",
            json!(380.),
            (0.6, 0.6),
        ),
        Edit(
            "a table in the other",
            "/buildings/0/storeys/0/rooms/1/floor/fixtures/0",
            json!({ "fixture": "table.plain", "x": 60, "y": 60 }),
            (0.6, 0.6),
        ),
        Edit(
            "the door",
            "/buildings/0/storeys/0/rooms/0/wall_max_x/openings/0/x",
            json!(80.),
            ALL,
        ),
        Edit(
            "a lamp of the circuit",
            "/buildings/0/storeys/0/rooms/0/ceiling/fixtures/0",
            json!({ "fixture": "lamp.ceiling.dome", "circuit": "hall", "x": 60, "y": 90 }),
            (0., 0.1),
        ),
        Edit(
            "a lamp put out",
            "/entities/1/keys/_light",
            json!("255 255 255 0"),
            (0., 0.3),
        ),
        Edit(
            "and lit again",
            "/entities/1/keys/_light",
            json!("255 90 90 250"),
            (0., 0.3),
        ),
        Edit("a box gone", "/brushes/1/max/2", json!(9.), (0.05, 0.35)),
        Edit(
            "a box out of the circuit's light",
            "/brushes/3",
            cube(470., 10.),
            (0.6, 0.6),
        ),
        // It stops light and has no face that would be new.
        Edit(
            "something unseen in the circuit's light",
            "/brushes/4",
            unseen([80., 80., 8.], [140., 140., 60.]),
            (0.6, 0.6),
        ),
        Edit(
            "a lamp alone",
            "/entities/2",
            light([-700., 500., 60.], 200, near),
            (0., 0.3),
        ),
        Edit(
            "the same twice",
            "/entities/3",
            light([-700., 500., 60.], 200, near),
            (0., 0.3),
        ),
        Edit(
            "and once",
            "/entities/3/keys/_light",
            json!("0 0 0 0"),
            (0., 0.3),
        ),
    ];
    follow(vec![file], DEFAULT, &ground(), edits);
}

#[test]
fn what_is_new_where_nothing_was_changes_the_light_around_it() {
    let far = [1500., 4000.];
    let file = json!({ "game": "hl2", "map": "m",
        "entities": [light([-900., -900., 120.], 2000, far)], "brushes": [cube(600., -600.)] });
    let edits = vec![
        Edit("a box in the sun", "/brushes/1", cube(-300., 700.), ALL),
        Edit(
            "one before the far lamp",
            "/brushes/2",
            json!({ "op": "add", "min": [-620., -620., 0], "max": [-580., -580., 100], "material": "a/box" }),
            ALL,
        ),
        // Of the ground around the first box only texels are lit again, and then its own light.
        Edit(
            "a lamp beside a box",
            "/entities/1",
            light([800., -900., 60.], 200, [60., 150.]),
            (0., 0.6),
        ),
        Edit(
            "one on the box alone",
            "/entities/2",
            light([616., -584., 60.], 200, [20., 58.]),
            (0., 0.6),
        ),
    ];
    follow(vec![file], DEFAULT, &ground(), edits);
}

/// Under a shelf none of it is in the way of the lamp, only of the light that the room hands on.
#[test]
fn something_unseen_in_the_shade_takes_the_light_of_a_circuit_from_around_it() {
    let lamp = json!([{ "fixture": "lamp.ceiling.dome", "circuit": "hall", "x": 60, "y": 60 }]);
    let mut file = rooms(&[lamp, json!([])], json!({ "hall": { "on": true } }));
    file["brushes"] =
        json!([{ "op": "add", "min": [40, 40, 60], "max": [80, 80, 64], "material": "a/box" }]);
    let under = unseen([50., 50., 8.], [70., 70., 40.]);
    let edits = vec![Edit("a box", "/brushes/1", under, ALL)];
    follow(vec![file], DEFAULT, &ground(), edits);
}

/// The ground between a wall and a box gets none of a lamp but by way of the box.
#[test]
fn shade_gets_the_light_that_a_new_face_hands_on() {
    let add = |min: [f32; 3], max: [f32; 3]| json!({ "op": "add", "min": min, "max": max, "material": "a/box" });
    let file = json!({ "game": "hl2", "map": "m",
        "entities": [light([-100., 0., 100.], 600, [200., 600.])],
        "brushes": [add([-20., -100., 0.], [-10., 100., 60.]), add([100., -100., 0.], [140., 100., 200.])] });
    let edits = vec![Edit(
        "a brighter lamp",
        "/entities/0/keys/_light",
        json!("255 255 255 1200"),
        ALL,
    )];
    follow(vec![file], DEFAULT, &ground(), edits);
}

#[test]
fn a_later_file_has_the_light_through_doors_of_a_fresh_bake() {
    let later = json!({ "game": "hl2", "map": "m", "brushes": [cube(-900., -900.)] });
    let edits = vec![
        Edit("a box by the door", "/brushes/1", cube(200., 120.), ALL),
        Edit("moved", "/brushes/1/min/1", json!(100.), ALL),
        Edit("a lamp by the door", "/brushes/1", cube(200., 220.), ALL),
        Edit("a box behind it", "/brushes/2", cube(320., 120.), ALL),
        Edit("away", "/brushes/1", cube(-900., 900.), ALL),
        Edit(
            "a lamp by it",
            "/entities",
            json!([light([-60., 120., 60.], 200, [60., 150.])]),
            ALL,
        ),
        Edit("moved", "/entities/0/origin/1", json!(140.), ALL),
        Edit("far off", "/entities/0/origin/0", json!(-700.), ALL),
    ];
    follow(vec![two_rooms(), later], DEFAULT, &ground(), edits);
}

#[test]
fn a_style_that_is_darker_is_baked_again() {
    let mut file = two_rooms();
    file["styles"] = json!([{ "style": "late", "light": { "brightness": 0.2 },
        "entities": [light([-200., -200., 60.], 200, [60., 200.])], "brushes": [cube(-240., -260.)] }]);
    let edits = vec![
        Edit("darker", "/styles/0/light/brightness", json!(0.1), ALL),
        Edit(
            "its lamp",
            "/styles/0/entities/0/origin/0",
            json!(-180.),
            (0., 0.5),
        ),
        Edit("its box", "/styles/0/brushes/0/max/2", json!(56.), ALL),
        Edit(
            "another lamp",
            "/styles/0/entities/1",
            light([300., -240., 60.], 200, [60., 200.]),
            (0., 0.6),
        ),
        Edit(
            "a shade before it",
            "/styles/0/brushes/1",
            cube(284., -256.),
            ALL,
        ),
    ];
    follow(vec![file], "late", &ground(), edits);
}

#[test]
fn what_stands_in_the_3d_skybox_shades_everything() {
    let mut world = ground();
    let rect = Rect {
        min: Vec2::new(19_500., -500.),
        max: Vec2::new(20_500., 500.),
    };
    let mut ground = quad("a/floor", UP, 0., rect, 64.);
    ground.background = true;
    world.surfaces.push(ground);
    solid(
        &mut world,
        [19_000., -999., 200.],
        [21_000., 999., 216.],
        "tools/toolsskybox",
    );
    world.background_camera = Some(modkit_core::BackgroundCamera {
        origin: Vec3::new(20_000., 0., 0.),
        scale: 16.,
    });
    let mut tower = cube(0., 0.);
    tower["in"] = json!("sky");
    tower["max"] = json!([96., 96., 128.]);
    let file = json!({ "game": "hl2", "map": "m", "brushes": [cube(600., -600.), tower] });
    let edits = vec![Edit("a wider tower", "/brushes/1/max/0", json!(320.), ALL)];
    follow(vec![file], DEFAULT, &world, edits);
}
