//! Shadows of thin models on the faces behind them.

use super::*;
use crate::bake::relight::shade::{Added, shade};
use crate::circuits::FIRST_STYLE;
use hl2_map_edit::baked::weights;

const LEFT: u16 = FIRST_STYLE;
const RIGHT: u16 = FIRST_STYLE + 3;
/// Where the lamps are, from the middle of the floor, and how high the bar is.
const LAMPS: (f32, f32) = (60., 150.);
const BAR: f32 = 9.;

/// A bar one unit thick and 60 long.
fn bar() -> BTreeMap<String, Vec<ConvexPiece>> {
    let corner = |n: u32| {
        let side = |bit: u32| if n & bit == 0 { -0.5 } else { 0.5 };
        Vec3::new(side(1), side(2) * 60., side(4))
    };
    let sides = [
        [0, 1, 3, 2],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 3, 7, 5],
    ];
    let halves = |[a, b, c, d]: [u32; 4]| [[a, b, c], [a, c, d]];
    let piece = ConvexPiece {
        vertices: (0..8).map(corner).collect(),
        indices: sides.into_iter().flat_map(halves).collect(),
    };
    BTreeMap::from([("a/bar.mdl".to_owned(), vec![piece])])
}

/// A lit floor under lamps of these styles, the first on the left, and the bar over it at `x`.
fn lit_floor(styles: &[u16], x: f32) -> World {
    lit(dark_floor(styles, x))
}

fn dark_floor(styles: &[u16], x: f32) -> World {
    let mut world = World::default();
    solid(
        &mut world,
        [-500., -500., -16.],
        [500., 500., 0.],
        "a/floor",
    );
    floor(&mut world, 0., 128.);
    for (style, side) in styles.iter().zip([-1., 1.]) {
        let mut lamp = lamp([side * LAMPS.0, 0., LAMPS.1]);
        lamp.properties.push(("style".into(), style.to_string()));
        world.entities.push(lamp);
    }
    let keys = [
        ("classname", "prop_dynamic".to_owned()),
        ("model", "a/bar.mdl".to_owned()),
        ("origin", format!("{x} 0 {BAR}")),
        ("_lightingshadow", "1".to_owned()),
    ];
    world.entities.push(Entity {
        properties: keys.map(|(key, value)| (key.to_owned(), value)).to_vec(),
    });
    world
}

fn lit(mut world: World) -> World {
    let mut before = Before::new(&world, true);
    before.count = (0, 0);
    let (bakes, none) = Default::default();
    let mut supply = Supply::new(&bakes, &none, Missing::Bake);
    light(&mut world, &bar(), (&before, &mut supply, &Name::default()));
    world
}

fn shaded(world: World) -> World {
    shaded_since(world, Added::to(&World::default()))
}

fn shaded_since(mut world: World, added: Added) -> World {
    shade(&mut world, &bar(), (&added, &Crew::default()));
    world
}

/// The floor's faces at a point, each with the light there: of a style, or the plain.
fn light_at(world: &World, p: Vec2, style: Option<u16>) -> Vec<f32> {
    let p = p.extend(0.);
    let mut found = Vec::new();
    for surface in &world.surfaces {
        for t in surface.indices.as_chunks::<3>().0 {
            let corners = t.map(|i| &surface.vertices[i as usize]);
            let w = weights(corners.map(|v| v.position), p);
            if w.iter().any(|w| *w < 0.) {
                continue;
            }
            let uv: Vec2 = corners.iter().zip(w).map(|(v, w)| v.light_uv * w).sum();
            let page = surface.lightmap.unwrap();
            let Some(style) = style else {
                found.push(sample(&world.lightmaps[page], uv).x);
                continue;
            };
            let at = (uv * super::super::page::size(&world.lightmaps[page]) - 0.5).round();
            let (x, y) = (at.x as usize, at.y as usize);
            let record = world.lightmap_styles.iter().find(|r| {
                r.page == page
                    && (r.x..r.x + r.width).contains(&x)
                    && (r.y..r.y + r.height).contains(&y)
            });
            let record = record.expect("a switched face");
            let layer = record.styles.iter().find(|(of, _)| *of == style).unwrap();
            found.push(layer.1[(y - record.y) * record.width + x - record.x][0]);
        }
    }
    found
}

/// Where along x, in quarters of a unit, this light is less than half of what it was.
fn dark(before: &World, after: &World, style: Option<u16>) -> Vec<f32> {
    let places = (-160..160).map(|n| n as f32 / 4. + 0.01);
    let is_dark = |x: &f32| {
        let p = Vec2::new(*x, 0.37);
        light_at(after, p, style)[0] < light_at(before, p, style)[0] * 0.5
    };
    places.filter(is_dark).collect()
}

/// Asserts that it is dark in one band of about the bar's width, whose middle is at `x`.
fn assert_band(dark: &[f32], x: f32) {
    let (Some(first), Some(last)) = (dark.first(), dark.last()) else {
        panic!("no shadow at {x}");
    };
    assert!(((first + last) / 2. - x).abs() < 1., "{first} to {last}");
    assert!((0.25..=3.).contains(&(last - first)), "{first} to {last}");
}

/// Where a lamp at `from` throws the shadow of a bar at `x`.
fn thrown(from: f32, x: f32) -> f32 {
    from + (x - from) * LAMPS.1 / (LAMPS.1 - BAR)
}

#[test]
fn a_bar_throws_a_shadow_where_the_lamp_says_and_it_moves_with_the_bar() {
    for x in [0., 20.] {
        let before = lit_floor(&[0], x);
        let after = shaded(before.clone());
        let dark: Vec<f32> = dark(&before, &after, None);
        assert_band(&dark, thrown(-LAMPS.0, x));
    }
}

#[test]
fn each_lamp_has_the_shadow_in_its_own_light() {
    let before = lit_floor(&[LEFT, RIGHT], 0.);
    let after = shaded(before.clone());
    assert_band(&dark(&before, &after, Some(LEFT)), thrown(-LAMPS.0, 0.));
    assert_band(&dark(&before, &after, Some(RIGHT)), thrown(LAMPS.0, 0.));
}

/// A style dims the light of the day's files before it adds its own.
#[test]
fn a_dimmed_lamp_has_the_same_shadow() {
    let bright = lit_floor(&[0], 0.);
    let mut before = bright.clone();
    let mut added = Added::to(&World::default());
    let keys = serde_json::json!({ "light": { "brightness": 0.3 } });
    let night: crate::outdoors::Outdoors = serde_json::from_value(keys).unwrap();
    assert!(night.dim(&mut before, &mut added) > 0);
    let after = shaded_since(before.clone(), added);
    let whole = shaded(bright.clone());
    for n in -80..80 {
        let p = Vec2::new(n as f32 / 2. + 0.01, 0.37);
        let left = |before: &World, after: &World| {
            light_at(after, p, None)[0] / light_at(before, p, None)[0]
        };
        let (dim, full) = (left(&before, &after), left(&bright, &whole));
        assert!((dim - full).abs() < 0.02, "{p}: {dim} {full}");
    }
}

#[test]
fn of_two_bars_that_cross_both_throw_all_of_theirs() {
    let mut world = dark_floor(&[0], 0.);
    let mut across = world.entities.last().unwrap().clone();
    across.properties.push(("angles".into(), "0 90 0".into()));
    world.entities.push(across);
    let before = lit(world);
    let after = shaded(before.clone());
    let first = thrown(-LAMPS.0, 0.);
    // Under the first, and beside it, where only the second's falls but the first made the texels.
    for x in [-2.5, -2., 0., 2., 2.5, 12.] {
        let p = Vec2::new(first + x, 0.2);
        let (was, is) = (light_at(&before, p, None), light_at(&after, p, None));
        assert_eq!(is.len(), 1, "{x}");
        assert!(is[0] < was[0] * 0.5, "{x}: {} {}", was[0], is[0]);
    }
}

#[test]
fn the_rest_of_the_floor_keeps_its_light_and_has_no_gap() {
    let before = lit_floor(&[0], 0.);
    let after = shaded(before.clone());
    assert_eq!(after.surfaces.len(), before.surfaces.len() + 1);
    let strip = &after.surfaces.last().unwrap().vertices;
    let places = || strip.iter().map(|v| v.position.truncate());
    let (low, high) = (
        places().fold(Vec2::MAX, Vec2::min),
        places().fold(Vec2::MIN, Vec2::max),
    );
    assert!((high - low).max_element() < 80., "{low} to {high}");
    for n in 0..64 * 64 {
        let p = Vec2::new((n % 64) as f32, (n / 64) as f32) * 3.97 - Vec2::new(125.3, 124.1);
        let (was, is) = (light_at(&before, p, None), light_at(&after, p, None));
        assert_eq!(is.len(), 1, "{p}");
        if p.cmplt(low).any() || p.cmpgt(high).any() {
            assert!((was[0] - is[0]).abs() < 1e-4, "{p}: {} {}", was[0], is[0]);
        }
    }
    for n in 1..40 {
        let along = low.lerp(high, n as f32 / 40.);
        for p in [
            Vec2::new(along.x, low.y),
            Vec2::new(along.x, high.y),
            Vec2::new(low.x, along.y),
            Vec2::new(high.x, along.y),
        ] {
            let inside = p.clamp(low + 0.01, high - 0.01);
            let (was, is) = (light_at(&before, p, None), light_at(&after, inside, None));
            assert!((was[0] - is[0]).abs() < 0.004, "{p}: {} {}", was[0], is[0]);
        }
    }
}

/// As in a draft, where the light that faces hand on is another than in the finished light.
#[test]
fn what_faces_hand_on_changes_no_strip() {
    let of = |reflects| {
        // A ceiling hands light on to the floor.
        let mut world = dark_floor(&[0, RIGHT], 0.);
        solid(
            &mut world,
            [-128., -128., 200.],
            [128., 128., 216.],
            "a/floor",
        );
        let whole = Rect {
            min: Vec2::splat(-128.),
            max: Vec2::splat(128.),
        };
        let ceiling = quad("a/floor", Facing { sign: -1., ..UP }, 200., whole, 64.);
        world.surfaces.push(ceiling);
        let reflects = Vec3::splat(reflects);
        world.reflectivity.insert("a/floor".into(), reflects);
        let world = shaded(lit(world));
        let corners = |s: &Surface| {
            let vertices = s.vertices.iter();
            let corners = vertices.map(|v| (v.position, v.light_uv)).collect();
            (s.lightmap, s.indices.clone(), corners)
        };
        let faces: Vec<(_, _, Vec<_>)> = world.surfaces.iter().map(corners).collect();
        (faces, light_at(&world, Vec2::new(-90., 60.), None))
    };
    let (some, more) = (of(0.2), of(0.6));
    assert!(some.1[0] != more.1[0], "their light is the same");
    assert_eq!(some.0, more.0);
}

#[test]
fn a_model_that_does_not_ask_for_it_throws_none() {
    let mut world = lit_floor(&[0], 0.);
    let bar = world.entities.last_mut().unwrap();
    bar.properties.retain(|(key, _)| key != "_lightingshadow");
    let (pages, faces) = (world.lightmaps.len(), world.surfaces.len());
    let world = shaded(world);
    assert_eq!(
        (world.lightmaps.len(), world.surfaces.len()),
        (pages, faces)
    );
}
