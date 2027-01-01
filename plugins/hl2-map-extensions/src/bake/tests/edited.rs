//! An edit is on screen at once, with the last finished light and what the edit changes of it.

use super::again::{cube, ground, light, set, two_rooms};
use super::finished::{Bench, lit, load};
use super::kept::{extensions, light_of};
use super::*;
use crate::circuits;
use crate::finished::Progress;
use crate::styles::DEFAULT;
use crate::{DESCRIPTORS, Library, MapExtensions};
use serde_json::{Value, json};

/// How far a lamp of these tests shines.
const NEAR: [f32; 2] = [60., 200.];

/// What reading the same texels from another page may come to: less than they can be apart.
const ROUND: f32 = 1e-5;

/// A game where edits are on screen before their light is finished, or one where they wait.
struct Game {
    own: MapExtensions,
    bench: Bench,
    style: &'static str,
    ground: World,
}

impl Game {
    fn new(style: &'static str, drafts: bool) -> Self {
        let own = extensions(None);
        if drafts {
            own.draft_light();
        }
        Self {
            own,
            bench: Bench::default(),
            style,
            ground: ground(),
        }
    }

    fn show(&self, file: &Value) -> World {
        let library = Library::parse(DESCRIPTORS, &[&file.to_string()]).unwrap();
        self.own.state().library = Arc::new(library.using(self.style).unwrap());
        load(&self.own, &self.ground)
    }

    /// The map with the finished light of what is on screen.
    fn finish(&self) -> World {
        self.bench.ask(&self.own);
        self.bench.work();
        if let Progress::Made(made) = self.bench.ask(&self.own) {
            self.own.show_light(made);
        }
        let world = load(&self.own, &self.ground);
        assert!(lit(&self.own));
        world
    }

    fn finished(&self, file: &Value) -> World {
        self.show(file);
        self.finish()
    }
}

/// The ground at a place.
fn tile(world: &World, p: Vec2) -> &Surface {
    let tile = world.surfaces.iter().rfind(|s| {
        let all = || s.vertices.iter().map(|v| v.position.truncate());
        let (lo, hi) = (all().reduce(Vec2::min), all().reduce(Vec2::max));
        let on = lo
            .zip(hi)
            .is_some_and(|(lo, hi)| p.cmpge(lo).all() && p.cmple(hi).all());
        s.material == "a/floor" && on
    });
    tile.expect("ground")
}

/// The light on the ground at a place.
fn on_ground(world: &World, p: Vec2) -> f32 {
    at(world, tile(world, p), p)[0]
}

/// What the lamp of the first circuit brings there.
fn switched(world: &World, p: Vec2) -> f32 {
    let tile = tile(world, p);
    let page = tile.lightmap.expect("lit");
    let size = page::size(&world.lightmaps[page]);
    let texel = (place(tile, p) * size).as_usizevec2();
    let mut records = world.lightmap_styles.iter().filter(|r| r.page == page);
    let inside = |r: &&modkit_core::StyledLightmap| {
        (r.x..r.x + r.width).contains(&texel.x) && (r.y..r.y + r.height).contains(&texel.y)
    };
    let Some(record) = records.rfind(inside) else {
        return 0.;
    };
    let n = (texel.y - record.y) * record.width + texel.x - record.x;
    let mut layers = record.styles.iter();
    let layer = layers.find(|(style, _)| *style == circuits::FIRST_STYLE);
    layer.map_or(0., |(_, light)| light[n][0])
}

/// The most that the light on the ground differs between two worlds, at the places that `count`.
fn most(a: &World, b: &World, count: impl Fn(Vec2) -> bool) -> f32 {
    let places = (0..62 * 62).map(|n| Vec2::new((n % 62) as f32, (n / 62) as f32) * 32. - 976.);
    let apart = places
        .filter(|p| count(*p))
        .map(|p| (on_ground(a, p) - on_ground(b, p)).abs());
    apart.fold(0., f32::max)
}

/// A map of two lamps far from each other, in the file's default or in its night, and a box.
fn two_lamps(style: &str) -> (Value, &'static str) {
    let lamps = json!([
        light([-200., -200., 60.], 300, NEAR),
        light([700., 700., 60.], 300, NEAR),
    ]);
    let mut file = json!({ "game": "hl2", "map": "m", "brushes": [cube(500., -500.)] });
    if style == DEFAULT {
        file["entities"] = lamps;
        return (file, "/entities");
    }
    file["styles"] = json!([{ "style": style, "light": { "brightness": 0.2 }, "entities": lamps,
        "brushes": [cube(-900., 900.)] }]);
    (file, "/styles/0/entities")
}

#[test]
fn a_moved_lamp_leaves_its_old_place_and_lights_the_new_one_at_once() {
    for style in [DEFAULT, "night"] {
        let (mut file, lamps) = two_lamps(style);
        let game = Game::new(style, true);
        let before = game.finished(&file);
        let (was, is) = (Vec2::new(-200., -200.), Vec2::new(-200., 300.));
        set(&mut file, &format!("{lamps}/0/origin/1"), json!(is.y));
        let draft = game.show(&file);
        assert!(!lit(&game.own), "{style}: not the finished light yet");
        let gone = on_ground(&before, was) - on_ground(&draft, was);
        let come = on_ground(&draft, is) - on_ground(&before, is);
        assert!(
            gone > 0.2 && come > 0.2,
            "{style}: {gone} gone, {come} came"
        );
        let far = |p: Vec2| p.distance(was) > 700. && p.distance(is) > 700.;
        let apart = most(&before, &draft, far);
        assert!(apart < ROUND, "{style}: {apart} where it does not reach");
        let finished = game.finish();
        let apart = most(&finished, &draft, |_| true);
        assert!(apart < 0.02, "{style}: {apart} from the finished light");
        // That is what a game has whose edits wait for it.
        let waits = Game::new(style, false);
        waits.show(&two_lamps(style).0);
        assert_eq!(light_of(&finished), light_of(&waits.show(&file)), "{style}");
    }
}

#[test]
fn an_added_box_has_its_shadow_at_once_and_leaves_none() {
    for style in [DEFAULT, "night"] {
        let (mut file, _) = two_lamps(style);
        let game = Game::new(style, true);
        let before = game.finished(&file);
        // Between the lamp and the ground beside it.
        let post = json!({ "op": "add", "min": [-150., -230., 8.], "max": [-142., -170., 60.],
            "material": "a/box" });
        set(&mut file, "/brushes/1", post);
        let (draft, shade) = (game.show(&file), Vec2::new(-120., -200.));
        assert!(!lit(&game.own));
        let less = on_ground(&before, shade) - on_ground(&draft, shade);
        assert!(less > 0.1, "{style}: {less} less in the shadow");
        let finished = game.finish();
        let apart = (on_ground(&draft, shade) - on_ground(&finished, shade)).abs();
        assert!(apart < 0.05, "{style}: {apart} from the finished light");
        // Taken out again by another way than back, so that no kept light is its own.
        file["brushes"].as_array_mut().unwrap().pop();
        set(&mut file, "/brushes/0/max/2", json!(44.));
        let draft = game.show(&file);
        assert!(!lit(&game.own));
        let left = (on_ground(&draft, shade) - on_ground(&before, shade)).abs();
        assert!(left < 0.05, "{style}: {left} of the shadow is left");
    }
}

/// The brightest light of each layer, by its lamps and doors.
fn layers(world: &World) -> BTreeMap<String, f32> {
    let mut all = BTreeMap::new();
    for (what, light) in crate::again_tests::light(world) {
        if let Some((_, layer)) = what.split_once(" side 0 of ") {
            let most = light.into_iter().fold(0., f32::max);
            let known = all.entry(layer.to_owned()).or_insert(0f32);
            *known = known.max(most);
        }
    }
    all
}

#[test]
fn light_through_open_doors_and_of_circuits_stays_as_things_are_edited() {
    let mut file = two_rooms();
    let game = Game::new(DEFAULT, true);
    let before = layers(&game.finished(&file));
    assert!(
        before.keys().any(|what| what.contains("by [")),
        "{before:?}"
    );
    file["brushes"] = json!([cube(400., 40.)]);
    let draft = layers(&game.show(&file));
    assert!(!lit(&game.own));
    assert_eq!(
        draft.keys().collect::<Vec<_>>(),
        before.keys().collect::<Vec<_>>()
    );
    for (what, had) in &before {
        let has = draft[what];
        assert!((has - had).abs() < had * 0.1, "{what}: {has} of {had}");
    }
}

/// Each draft starts from the last finished light, and only the last edit's light is finished.
#[test]
fn quick_edits_do_not_add_up_and_do_not_queue() {
    for style in [DEFAULT, "night"] {
        let (mut file, lamps) = two_lamps(style);
        let (game, other) = (Game::new(style, true), Game::new(style, true));
        game.finished(&file);
        other.finished(&file);
        let mut draft = World::default();
        for n in 1..=5 {
            set(
                &mut file,
                &format!("{lamps}/0/origin/0"),
                json!(-200. + n as f32 * 40.),
            );
            draft = game.show(&file);
            assert!(!lit(&game.own));
            assert!(matches!(game.bench.ask(&game.own), Progress::UnderWay));
        }
        assert_eq!(light_of(&draft), light_of(&other.show(&file)), "{style}");
        assert_eq!(
            light_of(&game.finish()),
            light_of(&other.finish()),
            "{style}"
        );
        // Of those before the last nothing was finished.
        set(&mut file, &format!("{lamps}/0/origin/0"), json!(-40.));
        game.show(&file);
        assert!(!lit(&game.own));
    }
}

/// An edit of the file itself under its night.
#[test]
fn the_night_lies_over_an_edit_of_its_day() {
    let (mut file, _) = two_lamps("night");
    file["entities"] = json!([light([-200., 500., 60.], 300, NEAR)]);
    let game = Game::new("night", true);
    let before = game.finished(&file);
    set(&mut file, "/entities/0/origin/0", json!(200.));
    let draft = game.show(&file);
    assert!(!lit(&game.own));
    let (was, is) = (Vec2::new(-200., 500.), Vec2::new(200., 500.));
    let gone = on_ground(&before, was) - on_ground(&draft, was);
    let come = on_ground(&draft, is) - on_ground(&before, is);
    assert!(gone > 0.04 && come > 0.04, "{gone} gone, {come} came");
    for lamp in [Vec2::splat(-200.), Vec2::splat(700.)] {
        let apart = most(&draft, &before, |p| p.distance(lamp) < 150.);
        assert!(apart < ROUND, "{lamp}: {apart}");
    }
    let apart = most(&game.finish(), &draft, |_| true);
    assert!(apart < 0.02, "{apart} from the finished light");
}

/// A switched lamp of the day moves near one of the night: what steady light the ground has
/// stays, with what the box beside the lamp hands on.
#[test]
fn the_night_keeps_its_light_where_only_switched_light_of_the_day_moves() {
    let (mut file, lamps) = two_lamps("night");
    set(&mut file, "/styles/0/brushes/1", cube(-160., -216.));
    let mut switched = light([-240., -160., 60.], 300, NEAR);
    switched["keys"]["style"] = json!(circuits::FIRST_STYLE.to_string());
    file["entities"] = json!([switched]);
    assert!(file.pointer(lamps).is_some());
    let switched = |world: &World| {
        let all = crate::again_tests::light(world).into_iter();
        let of = format!("side 0 of {}", circuits::FIRST_STYLE);
        all.filter(|(what, _)| what.ends_with(&of))
            .collect::<Vec<_>>()
    };
    let game = Game::new("night", true);
    let before = game.finished(&file);
    set(&mut file, "/entities/0/origin/0", json!(-280.));
    let draft = game.show(&file);
    assert!(!lit(&game.own));
    assert!(!switched(&before).is_empty() && switched(&before) != switched(&draft));
    let apart = most(&draft, &before, |_| true);
    assert!(apart < ROUND, "{apart}");
}

/// A box of the day shades one of two lamps of a circuit of the day: under the night that is taken
/// off once, and the other lamp's light stays.
#[test]
fn a_shadow_in_the_day_s_switched_light_falls_once_under_the_night() {
    let (mut file, _) = two_lamps("night");
    let lamp = |x: f32, y: f32| {
        let mut lamp = light([x, y, 60.], 300, NEAR);
        lamp["keys"]["style"] = json!(circuits::FIRST_STYLE.to_string());
        lamp
    };
    file["entities"] = json!([lamp(-240., 64.), lamp(-60., 64.)]);
    let game = Game::new("night", true);
    let before = game.finished(&file);
    let post = json!({ "op": "add", "min": [-216., 44., 8.], "max": [-208., 84., 54.],
        "material": "a/box" });
    set(&mut file, "/brushes/1", post);
    let draft = game.show(&file);
    assert!(!lit(&game.own));
    let finished = game.finish();
    let places = (0..40 * 40).map(|n| Vec2::new((n % 40) as f32, (n / 40) as f32) * 8. - 203.);
    let apart = |a: &World, b: &World| {
        let apart = places
            .clone()
            .map(|p| (switched(a, p) - switched(b, p)).abs());
        apart.fold(0., f32::max)
    };
    assert!(apart(&before, &finished) > 0.1, "no shadow");
    let apart = apart(&draft, &finished);
    assert!(apart < 0.05, "{apart} from the finished light");
}
