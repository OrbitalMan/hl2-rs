//! Lamps that can be switched: a layer of their own on the faces they reach.

use super::*;
use crate::circuits::FIRST_STYLE;
use modkit_core::StyledLightmap;

/// The lamp, on a style.
fn on(style: u16, at: [f32; 3]) -> Entity {
    let mut lamp = lamp(at);
    lamp.properties.push(("style".into(), style.to_string()));
    lamp
}

/// The layers of the face last added, by style, at the middle of its part of the page.
fn layers(world: &World) -> Vec<(u16, f32)> {
    let face = world.surfaces.iter().rfind(|s| !s.indices.is_empty());
    let page = face.expect("a face").lightmap.unwrap();
    let on_page = |f: &&StyledLightmap| f.page == page;
    let Some(face) = world.lightmap_styles.iter().find(on_page) else {
        return Vec::new();
    };
    let middle = face.height / 2 * face.width + face.width / 2;
    let light = face.styles.iter().map(|(s, l)| (*s, l[middle][0]));
    let light: Vec<_> = light.collect();
    let bumps = face.bump_styles.as_ref().unwrap();
    let own = light.iter().enumerate();
    for (n, (_, plain)) in own.filter(|(_, (style, _))| *style >= FIRST_STYLE) {
        let mean = bumps.iter().map(|b| b[n].1[middle][0]).sum::<f32>() / 3.;
        assert!((mean - plain).abs() < 0.01, "{mean} {plain}");
    }
    light
}

fn close(light: &[(u16, f32)], expected: &[(u16, f32)]) {
    let alike = |((s, a), (t, b)): (&(u16, f32), &(u16, f32))| s == t && (a - b).abs() < 0.05;
    let same = light.len() == expected.len() && light.iter().zip(expected).all(alike);
    assert!(same, "{light:?}, not {expected:?}");
}

#[test]
fn a_new_face_has_a_layer_of_each_style_and_plain_light_without_them() {
    let bake = |lamps: &[Entity]| {
        let mut world = open_ground(1., 0.2);
        let reflects = Vec3::splat(0.5);
        world.reflectivity.insert("a/floor".into(), reflects);
        solid(&mut world, [96., -128., 0.], [112., 128., 64.], "a/wall");
        world.entities = lamps.to_vec();
        let mut before = Before::new(&world, true);
        before.count = (0, 0);
        lit(&mut world, &models(), &before);
        world
    };
    let dark = bake(&[]);
    assert!(dark.lightmap_styles.is_empty());
    let (hall, stairs) = (FIRST_STYLE, FIRST_STYLE + 9);
    // One lamp on one style, two on the other.
    let lamps = [
        on(stairs, [0., 0., 128.]),
        on(hall, [0., 0., 128.]),
        on(hall, [0., 0., 128.]),
    ];
    let world = bake(&lamps);
    assert_eq!(dark.lightmaps[0].rgba, world.lightmaps[0].rgba);
    assert_eq!(dark.lightmaps[0].bump, world.lightmaps[0].bump);
    close(&layers(&world), &[(0, 1.2), (hall, 1.), (stairs, 0.5)]);
}

#[test]
fn the_maps_own_ground_takes_layers_that_follow_every_later_change() {
    let mut world = compiled(1.);
    let add = |w: &mut World| w.entities.push(on(FIRST_STYLE, [0., 0., 128.]));
    let (light, faces) = changed(&mut world, add, &[[0., 0.]]);
    assert_eq!(faces, 1);
    assert!(
        (light[0] - 1.2).abs() < 0.05,
        "plain light alone: {light:?}"
    );
    close(&layers(&world), &[(0, 1.2), (FIRST_STYLE, 0.5)]);

    // A second file's lamp, on its own style, beside the first one's.
    let other = FIRST_STYLE + 1;
    let add = |w: &mut World| w.entities.push(on(other, [0., 0., 128.]));
    changed(&mut world, add, &[]);
    close(
        &layers(&world),
        &[(0, 1.2), (FIRST_STYLE, 0.5), (other, 0.5)],
    );

    // A third one's box shades the ground from the sun and both lamps.
    let put = |w: &mut World| solid(w, [-32., -32., 64.], [32., 32., 96.], "a/box");
    let (light, _) = changed(&mut world, put, &[[0., 0.], [112., 0.]]);
    assert!(light[0] < 0.25 && light[1] > 1.1, "{light:?}");
    let shaded = layers(&world);
    assert!(shaded[0].1 < 0.25, "{shaded:?}");
    close(&shaded[1..], &[(FIRST_STYLE, 0.), (other, 0.)]);

    // Out of reach of all of it, the ground keeps what it has.
    let pages = world.lightmaps.len();
    let far = |w: &mut World| solid(w, [900., 900., 64.], [932., 932., 96.], "a/box");
    assert_eq!(changed(&mut world, far, &[]).1, 0);
    assert_eq!(world.lightmaps.len(), pages);
}

/// A wall at an angle has its box's lowest corner before its plane.
#[test]
fn a_slanted_wall_of_the_map_takes_the_layer_of_a_lamp_before_it() {
    let mut world = open_ground(1., 0.2);
    let n = Vec3::new(-1., -1., 0.).normalize();
    let along = Vec3::new(-n.y, n.x, 0.);
    for v in &mut world.surfaces[0].vertices {
        let (x, y) = (v.position.x, v.position.y);
        v.position = Vec3::new(64., 64., 128.) + along * x + Vec3::Z * y;
        v.normal = n;
    }
    bake(&mut world);
    let add = |lamp: [f32; 3]| move |w: &mut World| w.entities.push(on(FIRST_STYLE, lamp));
    let mut behind = world.clone();
    assert_eq!(changed(&mut behind, add([90., 90., 128.]), &[]).1, 0);
    assert_eq!(changed(&mut world, add([30., 30., 128.]), &[]).1, 1);
    let light = layers(&world);
    assert!(light.len() == 2 && light[1].1 > 0.5, "{light:?}");
}

/// The light a map's compiler switches is not followed, and its styles keep their numbers.
#[test]
fn ground_with_the_compilers_styles_takes_a_layer_and_keeps_the_rest() {
    let mut world = compiled(1.);
    let size = 128 / 8 + 1;
    let samples = |light: f32| vec![[light; 3]; size * size];
    let own = StyledLightmap {
        page: 0,
        x: 1,
        y: 1,
        width: size,
        height: size,
        styles: vec![(0, samples(0.75)), (33, samples(0.25))],
        bump_styles: None,
    };
    world.lightmap_styles.push(own);
    let put = |w: &mut World| solid(w, [-32., -32., 64.], [32., 32., 96.], "a/box");
    assert_eq!(
        changed(&mut world, put, &[]).1,
        0,
        "nothing of it is followed"
    );
    let add = |w: &mut World| w.entities.push(on(FIRST_STYLE, [0., 0., 48.]));
    assert_eq!(changed(&mut world, add, &[]).1, 1);
    let light = layers(&world);
    close(&light[..2], &[(0, 0.75), (33, 0.25)]);
    assert!(light[2].0 == FIRST_STYLE && light[2].1 > 0.7, "{light:?}");
    assert_eq!(world.lightmap_styles.len(), 2, "the map's own record stays");
}

#[test]
fn switched_light_bounces_onto_faces_turned_away_from_the_lamp() {
    let mut world = World::default();
    let reflects = Vec3::splat(0.8);
    world.reflectivity.insert("a/wall".into(), reflects);
    // Large reflector wall at x = 64..80 and a narrower occluder wall at x = 16..32.
    // The switched lamp at x = -32 lights the -x face at x = 64 around the occluder, while the
    // +x face at x = 32 faces away from the lamp and can only receive bounced switched light.
    solid(&mut world, [64., -128., 0.], [80., 128., 128.], "a/wall");
    solid(&mut world, [16., -64., 0.], [32., 64., 128.], "a/wall");
    world.surfaces.push(quad(
        "a/wall",
        Facing { axis: 0, sign: -1. },
        64.,
        Rect {
            min: Vec2::new(-128., 0.),
            max: Vec2::new(128., 128.),
        },
        64.,
    ));
    world.surfaces.push(quad(
        "a/wall",
        Facing { axis: 0, sign: 1. },
        32.,
        Rect {
            min: Vec2::new(-64., 0.),
            max: Vec2::new(64., 128.),
        },
        64.,
    ));
    world.entities.push(on(FIRST_STYLE, [-32., 0., 64.]));
    let mut before = Before::new(&world, true);
    before.count = (0, 0);
    lit(&mut world, &models(), &before);
    let away = &world.surfaces[1];
    let page = away.lightmap.expect("baked lightmap");
    let bounced = world
        .lightmap_styles
        .iter()
        .filter(|r| r.page == page)
        .flat_map(|r| r.styles.iter())
        .filter(|(style, _)| *style == FIRST_STYLE)
        .flat_map(|(_, samples)| samples.iter())
        .map(|rgb| rgb[0])
        .fold(0.0f32, f32::max);
    assert!(
        bounced > 0.01,
        "expected bounced switched light on away-facing wall, got {bounced}"
    );
}

/// Two walls with a lamp between them hand its light to each other. A later file's post by the lamp
/// takes the lamp's light where its shadow falls, and nothing of what the walls hand on.
#[test]
fn what_an_earlier_file_s_walls_hand_on_stays_as_a_later_file_shades_them() {
    let mut world = World::default();
    let reflects = Vec3::splat(0.8);
    world.reflectivity.insert("a/wall".into(), reflects);
    for (at, sign) in [(-64f32, 1.), (64., -1.)] {
        let behind = at - sign * 16.;
        let (low, high) = (behind.min(at), behind.max(at));
        solid(&mut world, [low, -128., 0.], [high, 128., 128.], "a/wall");
        let all = Rect {
            min: Vec2::new(-128., 0.),
            max: Vec2::new(128., 128.),
        };
        let facing = Facing { axis: 0, sign };
        world.surfaces.push(quad("a/wall", facing, at, all, 64.));
    }
    world.entities.push(on(FIRST_STYLE, [0., 0., 64.]));
    let mut before = Before::new(&world, true);
    before.count = (0, 0);
    lit(&mut world, &models(), &before);
    let was = layers(&world);
    let post = |w: &mut World| solid(w, [20., -60., 20.], [24., -44., 108.], "a/box");
    assert_eq!(changed(&mut world, post, &[]).1, 1);
    let is = layers(&world);
    assert_eq!(was.len(), is.len(), "{was:?} {is:?}");
    for ((_, was), (_, is)) in was.iter().zip(&is) {
        assert!((was - is).abs() < 1e-3, "{was} before the post, {is} now");
    }
}
