//! A style that dims the light of the map and brings lamps of its own.

use super::*;
use serde_json::{Value, json};

/// Open ground with the map's own lamp over it, under a file whose style `night` leaves a tenth
/// of the light and adds `entities`; the brush makes it a style that is lit.
fn night(own: Vec<WorldLight>, entities: Value) -> World {
    let map = json!({ "game": "hl2", "map": "m", "styles": [{ "style": "night",
        "light": { "brightness": 0.1 }, "entities": entities,
        "brushes": [{ "op": "add", "min": [900, 900, 0], "max": [916, 916, 16], "material": "a/box" }] }] });
    let mut world = open_ground(0., 0.2);
    std::sync::Arc::make_mut(world.lighting.as_mut().unwrap())
        .lights
        .extend(own);
    bake(&mut world);
    let library = crate::Library::parse(&[], &[&map.to_string()]).unwrap();
    let night = crate::MapExtensions::of(library.using("night").unwrap());
    night.extend("hl2", "m", &mut world, &models());
    world
}

fn spot(at: [f32; 3], strength: u32) -> Value {
    json!({ "op": "add", "class": "light_spot", "origin": at, "angles": [90, 0, 0],
        "keys": { "_light": format!("255 255 255 {strength}"), "_inner_cone": "20", "_cone": "60",
                  "_exponent": "1", "_fifty_percent_distance": "300", "_zero_percent_distance": "900" } })
}

/// The light of the lamps at `x` on the ground: as baked, and as a model there gets it.
fn on_both(world: &World, x: f32) -> (f32, f32) {
    let ground = world.surfaces.iter().rfind(|s| s.material == "a/floor");
    let p = Vec2::new(x, 0.);
    let baked = at_color(world, ground.unwrap(), p).x - 0.02;
    let p = p.extend(0.);
    let lamps = modkit_core::lighting::LightState {
        ambient: Default::default(),
        ..world.lighting.as_ref().unwrap().state_at(p)
    };
    (baked, lamps.vertex_light(p, Vec3::Z, false).x)
}

#[test]
fn a_style_s_lamp_lights_walls_and_models_alike_and_in_full() {
    let world = night(Vec::new(), json!([spot([0., 0., 128.], 255)]));
    let (under, _) = on_both(&world, 0.);
    assert!(under > 0.5, "dimmed with the daylight: {under}");
    for x in [0., 40., 80., 120.] {
        let (baked, model) = on_both(&world, x);
        assert!((baked - model).abs() < 0.07 * under, "{x}: {baked} {model}");
    }
}

#[test]
fn the_map_s_own_lamps_are_dimmed_alike() {
    let own = WorldLight {
        origin: Vec3::new(0., 0., 128.),
        attenuation: [1., 0., 0.],
        ..recorded(EmitType::Point, Vec3::ZERO, 2.)
    };
    let (baked, model) = on_both(&night(vec![own], json!([])), 0.);
    assert!((baked - 0.2).abs() < 0.01, "{baked}");
    assert!((model - 0.2).abs() < 0.01, "{model}");
}

/// The light of a lamp ends where it is too faint to see, and nowhere before.
#[test]
fn a_strong_lamp_lights_ground_farther_than_changes_are_followed() {
    let world = night(
        Vec::new(),
        json!([{ "op": "add", "class": "light", "origin": [-600, 0, 200],
        "keys": { "_light": "255 255 255 1000", "_fifty_percent_distance": "560", "_zero_percent_distance": "1200" } }]),
    );
    for x in [-120., -60., 0., 60., 120.] {
        let (baked, model) = on_both(&world, x);
        assert!(
            baked > 0.1 && (baked - model).abs() < 0.05 * model,
            "{x}: {baked} {model}"
        );
    }
}

/// Doors and boards that were there are brush entities, and some models have light of their own:
/// neither is a wall, and both stand in the light of the lamp.
#[test]
fn what_stood_there_before_a_style_gets_the_light_of_its_lamps() {
    let map = json!({ "game": "hl2", "map": "m", "styles": [{ "style": "night",
        "light": { "brightness": 0.1 }, "entities": [spot([0., 0., 128.], 255)],
        "brushes": [{ "op": "add", "min": [900, 900, 0], "max": [916, 916, 16], "material": "a/box" }] }] });
    let mut world = open_ground(0., 0.2);
    bake(&mut world);
    // The ground again as a board 32 up, on the page it has.
    let face = world.surfaces[0].clone();
    world.brush_models.push(modkit_core::BrushModel {
        id: 7,
        surfaces: vec![face],
        ..Default::default()
    });
    let entity = |keys: [(&str, &str); 3]| Entity {
        properties: keys.map(|(k, v)| (k.to_owned(), v.to_owned())).into(),
    };
    world.surfaces[0].indices.clear();
    world.entities.push(entity([
        ("classname", "func_door"),
        ("model", "*7"),
        ("origin", "0 0 32"),
    ]));
    world.entities.push(entity([
        ("classname", "prop_dynamic"),
        ("model", "a.mdl"),
        ("origin", "0 0 32"),
    ]));
    world.model_ambient.insert(1, ModelAmbient::default());
    let was = world.clone();
    let library = crate::Library::parse(&[], &[&map.to_string()]).unwrap();
    let night = crate::MapExtensions::of(library.using("night").unwrap());
    night.extend("hl2", "m", &mut world, &models());

    let board = &world.brush_models[0].surfaces[0];
    assert!(at_color(&world, board, Vec2::ZERO).x > 0.5);
    assert!(world.model_ambient[&1].cube[4].x > 0.5);
    // A live map takes other light on its own doors, not other faces.
    let faces = |world: &World| format!("{:?}", world.brush_models[0].surfaces);
    assert_eq!(faces(&world), faces(&was));
}

/// A model whose middle is in the shade of the lamps, as a door's inside its frame is, has the
/// light of the map's samples alone: the lit ground under it shows there, and as for the compiler
/// no brush without a lit face is in the way.
#[test]
fn the_map_s_samples_get_what_lit_ground_hands_on() {
    use modkit_core::lighting::{AmbientSample, LightLeaf};
    let sampled = |entities: Value| {
        let map = json!({ "game": "hl2", "map": "m", "styles": [{ "style": "night",
            "light": { "brightness": 0.1 }, "entities": entities,
            "brushes": [{ "op": "add", "min": [900, 900, 0], "max": [916, 916, 16], "material": "a/box" }] }] });
        let mut world = open_ground(0., 0.2);
        bake(&mut world);
        let lighting = std::sync::Arc::make_mut(world.lighting.as_mut().unwrap());
        lighting.leaves = vec![LightLeaf {
            contents: 0,
            flags: 0,
            mins: Vec3::new(-10., -10., 30.),
            maxs: Vec3::new(10., 10., 50.),
            ambient_count: 1,
            ambient_first: 0,
            sky_faces: Vec::new(),
            brushes: Vec::new(),
        }];
        lighting.ambient = vec![AmbientSample {
            cube: [Vec3::ONE; 6],
            position: [128; 3],
        }];
        let wall = Aabb {
            min: Vec3::new(-16., -16., 28.),
            max: Vec3::new(16., 16., 30.),
        };
        world.brushes.push(wall.brush(1));
        let sides = vec!["tools/toolsnodraw".to_owned(); 6];
        world.brush_side_materials.push(sides);
        let library = crate::Library::parse(&[], &[&map.to_string()]).unwrap();
        let night = crate::MapExtensions::of(library.using("night").unwrap());
        night.extend("hl2", "m", &mut world, &models());
        world.lighting.unwrap().ambient[0].cube
    };
    let (dark, lit) = (
        sampled(json!([])),
        sampled(json!([spot([0., 0., 128.], 255)])),
    );
    assert!((dark[5].x - 0.1).abs() < 1e-3, "{dark:?}");
    assert!(lit[5].x > dark[5].x + 0.05, "{lit:?}");
    assert!((lit[4].x - dark[4].x).abs() < 1e-3, "the sky: {lit:?}");
}
