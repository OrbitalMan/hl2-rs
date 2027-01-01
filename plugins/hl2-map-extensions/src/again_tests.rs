//! The installed station edited one thing after another, with what each edit leaves of the light
//! kept, against the same file with all its light made anew.

use crate::night_tests::{EDITS, build, edit};
use crate::tests::half_to_f32;
use crate::{DESCRIPTORS, Library, MAPS, MapExtensions, circuits, styles::DEFAULT};
use modkit_core::World;
use modkit_core::world_extension::ModelAmbient;
use std::collections::BTreeMap;

/// All light of a world by what it is of. A layer goes by its doors and lamps: the order in which
/// they were found gives its number.
pub(crate) fn light(world: &World) -> BTreeMap<String, Vec<f32>> {
    let named = world.entities.iter().filter_map(|e| {
        let (doors, of) = circuits::passage(e)?;
        Some((circuits::style(e)?, format!("{of} by {doors:?}")))
    });
    let named: BTreeMap<u16, String> = named.collect();
    let name = |style: u16| named.get(&style).cloned().unwrap_or(style.to_string());
    let mut all = BTreeMap::new();
    for (n, page) in world.lightmaps.iter().enumerate() {
        let sides = page.bump.iter().flat_map(|sides| sides.iter());
        for (side, texels) in [&page.rgba].into_iter().chain(sides).enumerate() {
            let texels = texels.iter().map(|bits| half_to_f32(*bits));
            all.insert(format!("page {n} side {side}"), texels.collect());
        }
    }
    for face in &world.lightmap_styles {
        let place = (face.page, face.x, face.y);
        let sides = face.bump_styles.iter().flatten();
        for (side, styles) in [&face.styles].into_iter().chain(sides).enumerate() {
            for (style, texels) in styles {
                let texels = texels.iter().flatten().copied().collect();
                all.insert(
                    format!("face {place:?} side {side} of {}", name(*style)),
                    texels,
                );
            }
        }
    }
    let mut model = |what: String, light: &ModelAmbient| {
        let plain = (String::from("plain"), &light.cube);
        let styles = light
            .styles
            .iter()
            .map(|(style, cube)| (name(*style), cube));
        for (style, cube) in [plain].into_iter().chain(styles) {
            let cube = cube.iter().flat_map(|side| side.to_array()).collect();
            all.insert(format!("{what} of {style}"), cube);
        }
    };
    for (n, own) in &world.model_ambient {
        model(format!("model {n}"), own);
    }
    for (n, volume) in world.ambient_volumes.iter().enumerate() {
        for (place, own) in &volume.samples {
            model(format!("room {n} at {place}"), own);
        }
    }
    let samples = world.lighting.iter().flat_map(|own| &own.ambient);
    let samples = samples.flat_map(|sample| sample.cube.iter().flat_map(|side| side.to_array()));
    all.insert("samples".into(), samples.collect());
    all
}

/// The most that two lights differ, and where. What one alone has counts whole.
pub(crate) fn apart(a: &World, b: &World) -> (f32, String) {
    let (a, b) = (light(a), light(b));
    let mut most = (0., String::new());
    for (what, one) in a
        .iter()
        .chain(b.iter().filter(|(what, _)| !a.contains_key(*what)))
    {
        let other = b.get(what).filter(|_| a.contains_key(what));
        if other.is_some_and(|other| other.len() != one.len()) {
            return (f32::INFINITY, format!("{what} has another size"));
        }
        for (n, value) in one.iter().enumerate() {
            let other = other.map_or(0., |other| other[n]);
            // Of bright light a share: a half has eleven bits.
            let apart = (value - other).abs() / value.abs().max(1.);
            if apart > most.0 {
                most = (apart, format!("{what}, number {n}: {value} and {other}"));
            }
        }
    }
    most
}

/// Less than a screen shows of light that is 1 where it is white.
const SAME: f32 = 1. / 255.;

fn extensions() -> MapExtensions {
    MapExtensions::of(Library::parse(DESCRIPTORS, MAPS).unwrap())
}

#[test]
#[ignore = "needs the owned installation"]
fn owned_station_edited_has_the_light_of_a_fresh_bake() {
    let folder = std::env::temp_dir().join(format!("hl2-map-ext-again-{}", std::process::id()));
    let started = || {
        let own = extensions();
        own.keep_light_in(folder.clone());
        own
    };
    let [_, _, lamp, column, night, _] = EDITS;
    let back = |(what, from, to)| (what, to, from);
    let door = (
        "a moved door",
        r#""opening": "door.sliding", "x": 88"#,
        r#""opening": "door.sliding", "x": 84"#,
    );
    let steps = [
        vec![lamp],
        vec![column],
        vec![night],
        vec![back(lamp), back(column)],
        vec![door],
    ];
    let mut text = MAPS[0].to_owned();
    let mut kept = started();
    let mut before = [DEFAULT, "night"].map(|style| build(&kept, &text, style));
    let mut failed = Vec::new();
    for (n, changes) in steps.into_iter().enumerate() {
        for change in &changes {
            text = edit(&text, *change);
        }
        let change = changes[0];
        if n == 3 {
            // The game starts again: the files have all but the looks.
            kept = started();
        }
        let fresh = extensions();
        let mut moved = 0;
        for (style, before) in [DEFAULT, "night"].into_iter().zip(&mut before) {
            let (one, other) = (build(&kept, &text, style), build(&fresh, &text, style));
            let (most, place) = apart(&one, &other);
            eprintln!("{}, {style}: {most} at {place}", change.0);
            if most > SAME {
                failed.push((change.0, style, most, place));
            }
            moved += usize::from(apart(before, &one).0 > SAME);
            *before = one;
        }
        assert!(moved > 0, "{} is an edit that no light shows", change.0);
    }
    drop(kept);
    std::fs::remove_dir_all(folder).unwrap();
    assert!(failed.is_empty(), "{failed:#?}");
}
