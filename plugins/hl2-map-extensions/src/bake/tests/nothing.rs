//! A style that moves the sun: what shines then, and the map's light made from nothing by it.

use super::*;
use crate::{DESCRIPTORS, Library, NO_MODELS};
use modkit_core::StyledLightmap;
use modkit_core::lighting::{AmbientSample, LightLeaf};
use serde_json::{Value, json};

/// The open ground with a post on it, compiled under a sun straight above.
fn posted() -> World {
    let mut world = open_ground(2., 0.2);
    solid(&mut world, [-16., -128., 0.], [16., 128., 48.], "a/box");
    bake(&mut world);
    world
}

/// The world as a style `n` with these keys shows it, and its light as `missing` says.
fn shown(world: World, keys: Value, missing: Missing) -> World {
    built(world, (json!([]), keys), missing)
}

/// The same with brushes of the file itself.
fn built(mut world: World, (brushes, keys): (Value, Value), missing: Missing) -> World {
    let mut style = json!({ "style": "n" });
    let own = keys.as_object().unwrap().clone();
    style.as_object_mut().unwrap().extend(own);
    let file = json!({ "game": "hl2", "map": "m", "brushes": brushes, "styles": [style] });
    let file = file.to_string();
    let library = Library::parse(DESCRIPTORS, &[&file]).unwrap();
    let library = library.using("n").unwrap();
    let (bakes, none) = Default::default();
    let mut supply = Supply::new(&bakes, &none, missing);
    library.apply(("hl2", "m"), &mut world, (&mut supply, &NO_MODELS));
    world
}

/// The plain light of the ground there.
fn ground(world: &World, x: f32) -> f32 {
    // A face that is lit anew leaves its corners where it was.
    let over = |face: &&Surface| {
        let used = face.indices.iter().map(|i| &face.vertices[*i as usize]);
        let (mut min, mut max) = (f32::MAX, f32::MIN);
        used.clone()
            .for_each(|v| (min, max) = (min.min(v.position.x), max.max(v.position.x)));
        !face.background && used.clone().all(|v| v.normal.z > 0.9) && (min..max).contains(&x)
    };
    at_color(
        world,
        world.surfaces.iter().find(over).unwrap(),
        Vec2::new(x, 0.),
    )
    .x
}

/// The sun 45 degrees up on the side of +x.
fn beside() -> Value {
    json!({ "position": [180, 45] })
}

#[test]
fn the_map_is_lit_anew_from_where_a_style_has_the_sun() {
    let world = posted();
    let sides = [-40., 40., 100.].map(|x| ground(&world, x));
    assert!(sides.iter().all(|l| *l > 2.), "{sides:?}");
    let keys = json!({ "sun": beside(), "light": { "brightness": 0.5 }, "sky_light": { "brightness": 0 } });
    for missing in [Missing::Bake, Missing::Draft] {
        let moved = shown(world.clone(), keys.clone(), missing);
        let [shade, lit, far] = [-40., 40., 100.].map(|x| ground(&moved, x));
        assert!(shade < 0.02, "{missing:?}: no sky light: {shade}");
        let sun = 2. * 0.5 * 45f32.to_radians().sin();
        assert!(
            (lit - sun).abs() < 0.03 && (far - sun).abs() < 0.03,
            "{missing:?}: {lit} {far}"
        );
    }
    // Where the map's own sun is, its compiled light stays as it is.
    let same = json!({ "sun": { "position": [0, 90], "disc": { "position": [10, 20] } } });
    let same = shown(world.clone(), same, Missing::Bake);
    let kept = std::iter::zip(&same.lightmaps, &world.lightmaps);
    assert!(kept.into_iter().all(|(a, b)| std::sync::Arc::ptr_eq(a, b)));
}

#[test]
fn the_sky_is_scaled_by_itself_or_as_the_sun_is() {
    let shade = |keys: Value| ground(&shown(posted(), keys, Missing::Bake), -40.);
    let own = shade(
        json!({ "sun": beside(), "light": { "brightness": 0 }, "sky_light": { "brightness": 2 } }),
    );
    let both = shade(json!({ "sun": beside(), "light": { "brightness": 0.5 } }));
    // What the post leaves of 0.2 from all over.
    assert!((0.25..0.42).contains(&own), "{own}");
    assert!((0.06..0.14).contains(&both), "{both}");
}

#[test]
fn light_of_panes_and_lamps_that_a_style_changes_is_changed_in_the_record() {
    let mut world = open_ground(2., 0.2);
    let rect = Rect {
        min: Vec2::splat(-8.),
        max: Vec2::splat(8.),
    };
    for (z, material) in [(100., "a/pane"), (200., "a/other")] {
        world.surfaces.push(quad(material, UP, z, rect, 64.));
    }
    world.brush_models.push(modkit_core::BrushModel {
        id: 1,
        mins: Vec3::splat(-8.),
        maxs: Vec3::splat(8.),
        surfaces: vec![quad("a/other", UP, 0., rect, 64.)],
        ..Default::default()
    });
    let entity = |pairs: &[(&str, &str)]| Entity {
        properties: pairs.iter().map(|&(k, v)| (k.into(), v.into())).collect(),
    };
    let lamp = |z: &str, id: &str| {
        let at = format!("0 0 {z}");
        let light = ("_light", "255 255 255 200");
        entity(&[
            ("classname", "light"),
            ("origin", &at),
            ("hammerid", id),
            light,
        ])
    };
    world.entities = vec![
        entity(&[
            ("classname", "func_brush"),
            ("model", "*1"),
            ("origin", "0 0 300"),
            ("hammerid", "1"),
        ]),
        lamp("400", "2"),
        lamp("410", "3"),
        lamp("420", "4"),
        lamp("430", "5"),
    ];
    let lighting = std::sync::Arc::make_mut(world.lighting.as_mut().unwrap());
    let kinds = [EmitType::Surface, EmitType::Point];
    for (z, kind) in [
        (100., 0),
        (200., 0),
        (300., 0),
        (400., 1),
        (410., 1),
        (420., 1),
    ] {
        let mut light = recorded(kinds[kind], Vec3::Z, 8.);
        light.origin = Vec3::new(2., 3., z) * if kind == 0 { Vec3::ONE } else { Vec3::Z };
        light.attenuation = [0., 0., 1.];
        lighting.lights.push(light);
    }
    // A switched lamp burns as the compiler had it, on faces as on models.
    let mut switched = lighting.lights.last().unwrap().clone();
    (switched.origin, switched.style) = (Vec3::Z * 430., 32);
    lighting.lights.push(switched);
    let keys = json!({
        "sun": beside(),
        "materials": { "a/pane": { "base": "a/pane", "glow": 0.1 } },
        "entities": [
            { "hammerid": 1, "op": "remove" },
            { "hammerid": 2, "op": "remove" },
            { "hammerid": 5, "op": "remove" },
            { "hammerid": 3, "keys": { "_light": "255 255 255 50" } }
        ]
    });
    let moved = shown(world, keys, Missing::Bake);
    let left = &moved.lighting.as_ref().unwrap().lights;
    let left = left.iter().filter(|l| kinds.contains(&l.kind));
    let left: Vec<_> = left.map(|l| (l.origin.z, l.intensity.x)).collect();
    let lamps = [(400., 0.), (410., 2.), (420., 8.), (430., 8.)];
    assert_eq!(left, [&[(200., 8.)], &lamps[..]].concat());
}

#[test]
fn samples_the_skybox_least_light_and_switched_light_are_kept_up() {
    let mut world = posted();
    let page = world.surfaces[0].lightmap.unwrap();
    // The ground again as a brush entity with a least light, and as part of the 3D skybox.
    let mut sky = world.surfaces[0].clone();
    sky.background = true;
    let mut dim = world.surfaces[0].clone();
    for (face, z) in [(&mut sky, 200.), (&mut dim, -400.)] {
        face.vertices.iter_mut().for_each(|v| v.position.z += z);
        face.lightmap = Some(world.lightmaps.len());
        world.lightmaps.push(world.lightmaps[page].clone());
    }
    let (width, height) = (world.lightmaps[page].width, world.lightmaps[page].height);
    world.surfaces.push(sky);
    world.brush_models.push(modkit_core::BrushModel {
        id: 1,
        mins: Vec3::new(-128., -128., -401.),
        maxs: Vec3::new(128., 128., -399.),
        surfaces: vec![dim],
        ..Default::default()
    });
    world.entities.push(Entity {
        properties: [
            ("classname", "func_brush"),
            ("model", "*1"),
            ("_minlight", "4"),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .into(),
    });
    let (w, h) = (usize::from(width), usize::from(height));
    let all = |light: f32| vec![[light; 3]; w * h];
    world.lightmap_styles.push(StyledLightmap {
        page,
        x: 0,
        y: 0,
        width: w,
        height: h,
        styles: vec![(0, all(2.)), (32, all(0.5))],
        bump_styles: None,
    });
    let lighting = std::sync::Arc::make_mut(world.lighting.as_mut().unwrap());
    lighting.root = -1;
    lighting.leaves.push(LightLeaf {
        contents: 0,
        flags: 0,
        mins: Vec3::new(-128., -128., 0.),
        maxs: Vec3::new(128., 128., 500.),
        ambient_count: 1,
        ambient_first: 0,
        sky_faces: Vec::new(),
        brushes: Vec::new(),
    });
    lighting.ambient.push(AmbientSample {
        cube: [Vec3::splat(9.); 6],
        position: [220, 128, 20],
    });
    let moved = shown(
        world,
        json!({ "sun": beside(), "sky_light": {} }),
        Missing::Bake,
    );
    let sun = 2. * 45f32.to_radians().sin();
    let own = ground(&moved, 100.);
    assert!(
        (own - (sun + 0.2 + 0.5)).abs() < 0.06,
        "with its switched light: {own}"
    );
    let record = moved
        .lightmap_styles
        .iter()
        .find(|s| s.page == page)
        .unwrap();
    let styles: Vec<_> = record.styles.iter().map(|(style, _)| *style).collect();
    assert_eq!(styles, [0, 32]);
    let at = |face: &Surface| at_color(&moved, face, Vec2::new(100., 0.)).x;
    let sky = moved.surfaces.iter().find(|face| face.background).unwrap();
    assert!((at(sky) - sun - 0.2).abs() < 0.06, "{}", at(sky));
    let dim = at(&moved.brush_models[0].surfaces[0]);
    assert!((dim - 4. * 128. / 255.).abs() < 0.01, "{dim}");
    let cube = moved.lighting.as_ref().unwrap().ambient[0].cube;
    assert!(cube.iter().all(|side| side.x < 2.), "{cube:?}");
    assert!(cube.iter().any(|side| side.x > 0.1), "{cube:?}");
}

/// The record's `radius` cuts models off and no face (Source SDK `utils/vrad/lightmap.cpp`).
#[test]
fn a_lamp_lights_faces_past_the_end_of_its_light_for_models() {
    let lit = |radius: f32| {
        let mut world = open_ground(0., 0.);
        let lighting = std::sync::Arc::make_mut(world.lighting.as_mut().unwrap());
        let mut lamp = recorded(EmitType::Point, Vec3::ZERO, 10_000.);
        (lamp.origin, lamp.radius, lamp.attenuation) = (Vec3::Z * 100., radius, [0., 0., 1.]);
        lighting.lights.push(lamp);
        let chair = [
            ("classname", "prop_dynamic"),
            ("model", "models/chair.mdl"),
            ("origin", "0 0 20"),
        ];
        world.entities.push(Entity {
            properties: chair.map(|(k, v)| (k.into(), v.into())).into(),
        });
        bake(&mut world);
        let top = world.model_ambient[&0].cube[4].x;
        (ground(&world, 60.), top)
    };
    let ((near, dark), (all, top)) = (lit(8.), lit(0.));
    assert!(near > 0.5 && near == all, "{near} {all}");
    assert!(dark < 0.05 && top > 0.5, "{dark} {top}");
}

#[test]
fn what_a_file_adds_throws_its_shadow_away_from_the_moved_sun() {
    let post = |min: [i32; 3], max: [i32; 3]| json!([{ "op": "add", "min": min, "max": max, "material": "a/box" }]);
    let keys = json!({ "sun": beside(), "sky_light": { "brightness": 0 } });
    let post = post([-16, -128, 0], [16, 128, 48]);
    let mut world = open_ground(2., 0.2);
    bake(&mut world);
    let world = built(world, (post, keys), Missing::Bake);
    let [shade, lit] = [-40., 60.].map(|x| ground(&world, x));
    assert!(shade < 0.05 && lit > 1.3, "{shade} {lit}");
}
