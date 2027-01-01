//! Tall models, lit at each height by the lamps that reach it.

use super::*;
use crate::circuits::FIRST_STYLE;

const BELOW: u16 = FIRST_STYLE;
const ABOVE: u16 = FIRST_STYLE + 3;

/// A model lit from `height` up, over `span`.
fn model(height: f32, span: f32) -> Entity {
    let keys = [
        ("classname", "prop_dynamic".to_owned()),
        ("origin", "0 0 0".to_owned()),
        ("_lightingheight", height.to_string()),
        ("_lightingspan", span.to_string()),
    ];
    Entity {
        properties: keys.map(|(key, value)| (key.to_owned(), value)).to_vec(),
    }
}

/// A ladder through a floor, with a switched lamp in the room below and one in that above, and
/// models lit from one place at its heights.
#[test]
fn a_ladder_has_the_light_of_each_room_at_its_height_whichever_lamps_are_on() {
    let mut world = World::default();
    solid(
        &mut world,
        [-500., -500., 120.],
        [500., 500., 136.],
        "a/floor",
    );
    for (style, z) in [(BELOW, 100.), (ABOVE, 240.)] {
        let mut lamp = lamp([60., 0., z]);
        lamp.properties.push(("style".into(), style.to_string()));
        world.entities.push(lamp);
    }
    let first = world.entities.len();
    let step = 20.;
    world.entities.push(model(10., 11. * step));
    world
        .entities
        .extend((0..12).map(|n| model(10. + n as f32 * step, 0.)));
    bake(&mut world);

    let light = |n: usize, height: usize, on: &[u16]| {
        let own = world.model_ambient.get(&n)?;
        let (cube, profile) = own.lit(|style| f32::from(u8::from(on.contains(&style))));
        let level = profile.map_or(1., |profile| profile.levels[height]);
        Some(cube.iter().map(|side| side.x).sum::<f32>() * level)
    };
    let mut lit = 0;
    for on in [&[BELOW][..], &[ABOVE], &[BELOW, ABOVE], &[]] {
        for height in 0..12 {
            // None: in the floor.
            let Some(there) = light(first + 1 + height, 0, on) else {
                continue;
            };
            let own = light(first, height, on).unwrap();
            let enough = (own - there).abs() <= 0.02 * there + 0.004;
            assert!(enough, "{on:?} at {height}: {own}, not {there}");
            lit += usize::from(there > 0.1);
        }
    }
    assert!(lit > 12, "{lit}");
}
