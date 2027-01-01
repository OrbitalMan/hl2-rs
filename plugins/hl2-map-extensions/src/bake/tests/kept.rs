//! Light that is kept: for what, for how long, and what of it a file brings back.

use super::*;
use crate::MapExtensions;
use crate::bake::store::{Limits, Store};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// A folder of its own for a test, gone with it.
pub(super) struct Folder(PathBuf);

impl Folder {
    pub(super) fn new(name: &str) -> Self {
        let own = format!("hl2-map-ext-light-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(own);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
    pub(super) fn files(&self) -> Vec<String> {
        let files = fs::read_dir(&self.0).unwrap().flatten();
        let mut names: Vec<_> = files
            .map(|f| f.file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
    fn only(&self) -> PathBuf {
        let files = self.files();
        assert_eq!(files.len(), 1, "{files:?}");
        self.0.join(&files[0])
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A box over open ground, a circuit's lamp and a plain one, a model and what else `keys` say.
pub(super) fn file(keys: &str) -> String {
    format!(
        r#"{{ "game": "hl2", "map": "m", "circuits": {{ "hall": {{ "on": true }} }}, "entities": [
        {{ "op": "add", "class": "light", "origin": [60, 0, 40],
          "keys": {{ "_light": "255 255 255 200", "_fifty_percent_distance": "60", "_zero_percent_distance": "200" }} }},
        {{ "op": "add", "class": "prop_dynamic", "origin": [90, 0, 8], "keys": {{ "model": "models/chair.mdl" }} }}
        ], "brushes": [{{ "op": "add", "min": [-32, -32, 64], "max": [32, 32, 96], "material": "a/box" }}] {keys} }}"#
    )
}

/// A set of this one map file.
pub(super) fn set(text: &str) -> crate::Library {
    crate::Library::parse(crate::DESCRIPTORS, &[text]).unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// The ground as the set makes it, and the bakes of faces and of models that took.
fn built(
    extensions: &MapExtensions,
    library: crate::Library,
    ground: &World,
) -> (World, [usize; 2]) {
    extensions.state().library = Arc::new(library);
    let before = extensions.bakes.made();
    let mut world = ground.clone();
    extensions.extend("hl2", "m", &mut world, &models());
    let after = extensions.bakes.made();
    (world, [after[0] - before[0], after[1] - before[1]])
}

pub(super) fn extensions(folder: Option<&Folder>) -> MapExtensions {
    let extensions = MapExtensions::parse(crate::DESCRIPTORS, &[]).unwrap();
    folder
        .iter()
        .for_each(|f| extensions.keep_light_in(f.0.clone()));
    extensions
}

/// All the light a map shows.
pub(super) fn light_of(world: &World) -> String {
    let pages: Vec<_> = world.lightmaps.iter().map(|p| (&p.rgba, &p.bump)).collect();
    let samples = world.lighting.as_ref().map(|l| &l.ambient);
    format!(
        "{pages:?}{:?}{:?}{:?}",
        world.model_ambient, world.ambient_volumes, samples
    )
}

#[test]
fn only_what_changes_light_is_baked_again() {
    let (own, ground) = (extensions(None), compiled(2.));
    let base = file("");
    let bakes = |text: &str| built(&own, set(text), &ground).1;
    assert_eq!(bakes(&base), [1, 1]);
    assert_eq!(bakes(&base), [0, 0]);
    let with = |from: &str, to: &str| {
        assert!(base.contains(from), "{from}");
        base.replace(from, to)
    };
    for (what, text) in [
        ("a comment", format!("// one\n{base}")),
        ("reflections", file(r#", "reflections": { "a/floor": 2 }"#)),
        (
            "the state of a circuit",
            with(r#""on": true"#, r#""on": false"#),
        ),
        (
            "the sky, the sun and fog",
            file(r#", "skybox": "a", "sun": { "shadows": true }, "fog": {}"#),
        ),
        (
            "a style that is not in use",
            file(r#", "styles": [{ "style": "late" }]"#),
        ),
        (
            "gloss",
            with(r#""a/box""#, r#"{ "base": "a/box", "gloss": 0.5 }"#),
        ),
        (
            "an entity without light",
            with(
                r#""entities": ["#,
                r#""entities": [{ "op": "add", "class": "info_target", "origin": [0, 0, 8] },"#,
            ),
        ),
    ] {
        assert_eq!(bakes(&text)[0], 0, "{what}");
    }
    assert_eq!(
        bakes(&with("[90, 0, 8]", "[90, 9, 8]")),
        [0, 1],
        "a model alone"
    );
    for (what, from, to) in [
        ("a lamp's place", "[60, 0, 40]", "[60, 0, 41]"),
        ("its strength", "255 200", "255 201"),
        (
            "its reach",
            r#""_zero_percent_distance": "200""#,
            r#""_zero_percent_distance": "210""#,
        ),
        ("a brush", "[32, 32, 96]", "[32, 33, 96]"),
        (
            "a colour",
            r#""a/box""#,
            r#"{ "base": "a/box", "tint": [9, 99, 9] }"#,
        ),
        (
            "a glow",
            r#""a/box""#,
            r#"{ "base": "a/box", "glow": 0.5 }"#,
        ),
    ] {
        assert_eq!(bakes(&with(from, to)), [1, 1], "{what}");
    }
}

/// What the map itself says, one thing at a time.
#[test]
fn a_map_that_differs_is_baked_again() {
    type Change = fn(&mut World);
    let (own, ground) = (extensions(None), {
        let mut world = compiled(2.);
        world.model_instances.push(tree(60.));
        world
    });
    assert_eq!(built(&own, set(&file("")), &ground).1, [1, 1]);
    let changes: [(&str, Change); 9] = [
        ("a brush", |w| w.brushes[0].planes[0].distance += 1.),
        ("a material", |w| w.surfaces[0].material = "a/other".into()),
        ("its colour", |w| {
            w.reflectivity.insert("a/floor".into(), Vec3::splat(0.77));
        }),
        ("the sun", |w| {
            Arc::make_mut(w.lighting.as_mut().unwrap()).lights[0].intensity *= 1.1;
        }),
        ("the baked light", |w| {
            Arc::make_mut(&mut w.lightmaps[0]).rgba[40] += 1
        }),
        ("where a face takes it", |w| {
            w.surfaces[0].vertices[0].light_uv.x += 0.01
        }),
        ("a static prop", |w| w.model_instances[0].origin.x += 1.),
        ("a shadow it no longer casts", |w| {
            w.shadowless_static_props.insert(0);
        }),
        ("the dimming", |w| w.light_tint = Some([0.5; 3])),
    ];
    for (what, change) in changes {
        let mut world = ground.clone();
        change(&mut world);
        assert_eq!(built(&own, set(&file("")), &world).1, [1, 1], "{what}");
    }
    assert_eq!(
        built(&own, set(&file("")), &ground).1,
        [1, 1],
        "only the last few are kept"
    );
}

#[test]
fn what_was_used_last_stays() {
    let (own, ground) = (extensions(None), compiled(2.));
    let bakes = |n: usize| {
        let text = file("").replace("[60, 0, 40]", &format!("[60, 0, {}]", 40 + n));
        built(&own, set(&text), &ground).1[0]
    };
    assert_eq!(bakes(0), 1);
    for n in 1..12 {
        assert_eq!((bakes(n), bakes(0)), (1, 0), "{n}");
    }
}

#[test]
fn the_map_on_screen_has_its_light_again_whatever_is_kept() {
    let (own, ground) = (extensions(None), compiled(2.));
    let (shown, _) = built(&own, set(&file("")), &ground);
    own.on_screen("m");
    let again = || {
        own.bakes.forget();
        let before = own.bakes.made();
        let mut world = ground.clone();
        let shown = own.shown().unwrap();
        shown.extend("hl2", "m", &mut world, &models());
        (world, own.bakes.made()[0] - before[0])
    };
    let (world, made) = again();
    assert_eq!((light_of(&world), made), (light_of(&shown), 0));
    // Its files changed since: another face has no place for that light.
    let more = file("").replace(
        r#"[{ "op": "add", "min""#,
        r#"[{ "op": "add", "min": [64, 64, 0], "max": [72, 72, 8], "material": "a/box" },
            { "op": "add", "min""#,
    );
    own.state().shown.as_mut().unwrap().library = Arc::new(set(&more));
    let (world, made) = again();
    let (fresh, _) = built(&own, set(&more), &ground);
    assert_eq!((light_of(&world), made), (light_of(&fresh), 1));
}

#[test]
fn a_game_started_again_reads_the_light() {
    let (folder, ground) = (Folder::new("again"), compiled(2.));
    let text = file("");
    let (fresh, made) = built(&extensions(Some(&folder)), set(&text), &ground);
    assert_eq!(made, [1, 1]);
    folder.only();
    let (kept, made) = built(&extensions(Some(&folder)), set(&text), &ground);
    assert_eq!(made, [0, 0]);
    assert_eq!(light_of(&kept), light_of(&fresh));
    // Another lamp, then the first: the file has the last one.
    let other = text.replace("[60, 0, 40]", "[60, 0, 50]");
    let own = extensions(Some(&folder));
    assert_eq!(built(&own, set(&other), &ground).1, [1, 1]);
    assert_eq!(built(&own, set(&text), &ground).1, [1, 1]);
    assert_eq!(built(&own, set(&other), &ground).1, [0, 0]);
    drop(own);
    folder.only();
    assert_eq!(
        built(&extensions(Some(&folder)), set(&other), &ground).1,
        [0, 0]
    );
    // A model alone: the faces' light is read.
    let moved = other.replace("[90, 0, 8]", "[90, 9, 8]");
    assert_eq!(
        built(&extensions(Some(&folder)), set(&moved), &ground).1,
        [0, 1]
    );
}

#[test]
fn a_damaged_file_is_baked_again() {
    let (folder, ground) = (Folder::new("damaged"), compiled(2.));
    let build = || built(&extensions(Some(&folder)), set(&file("")), &ground);
    let fresh = light_of(&build().0);
    let path = folder.only();
    let whole = fs::read(&path).unwrap();
    let flipped = |at: usize| {
        let mut bytes = whole.clone();
        bytes[at] ^= 0x10;
        bytes
    };
    // The version, the head, the faces' light and the models', which ends the file.
    let places = [8, 30, whole.len() / 2, whole.len() - 3];
    let mut damaged: Vec<_> = places.into_iter().map(flipped).collect();
    damaged.extend([
        Vec::new(),
        whole[..20].to_vec(),
        whole[..whole.len() - 1].to_vec(),
    ]);
    damaged.push([&whole[..], b"more"].concat());
    damaged.push(vec![0xff; 4096]);
    for (n, bytes) in damaged.into_iter().enumerate() {
        fs::write(&path, bytes).unwrap();
        let (world, made) = build();
        assert!(made[0] + made[1] > 0, "{n}");
        assert!(light_of(&world) == fresh, "{n}");
        assert!(fs::read(&path).unwrap() == whole, "{n}: written anew");
    }
    assert_eq!(build().1, [0, 0]);
}

/// Each style has a file, beside that of what all styles have; the folder of another set is not
/// looked at, and a style that is gone takes its file along.
#[test]
fn styles_keep_their_light_side_by_side() {
    let (folder, ground) = (Folder::new("styles"), compiled(2.));
    let style = |name: &str, z: i32| {
        format!(
            r#"{{ "style": "{name}", "light": {{ "brightness": 0.2 }}, "entities": [{{ "op": "add", "class": "light",
            "origin": [0, 90, {z}], "keys": {{ "_light": "255 200 99 200", "_fifty_percent_distance": "60" }} }}],
            "brushes": [{{ "op": "add", "min": [90, 90, 0], "max": [99, 99, 9], "material": "a/post" }}] }}"#
        )
    };
    let text = |styles: &[String]| file(&format!(r#", "styles": [{}]"#, styles.join(",")));
    let of = |home: &str, text: &str, name: &str| {
        let mut library = set(text).using(name).unwrap();
        library.sources.folder = Some((home.into(), true));
        library
    };
    let both = text(&[style("dusk", 30), style("night", 50)]);
    let own = extensions(Some(&folder));
    let bakes = |library| built(&own, library, &ground).1[0];
    assert_eq!(bakes(of("a", &both, "default")), 1);
    assert_eq!(bakes(of("a", &both, "night")), 1);
    assert_eq!(bakes(of("a", &both, "dusk")), 1);
    assert_eq!(bakes(of("a", &both, "night")), 0);
    drop(own);
    assert_eq!(folder.files().len(), 3, "{:?}", folder.files());
    // Only the changed one is baked again, in place of what it was.
    let changed = text(&[style("dusk", 30), style("night", 60)]);
    for (name, made) in [("night", 1), ("dusk", 0), ("default", 0)] {
        let again = extensions(Some(&folder));
        assert_eq!(
            built(&again, of("a", &changed, name), &ground).1[0],
            made,
            "{name}"
        );
    }
    assert_eq!(folder.files().len(), 3);
    // Another folder's files are no part of this one.
    let other = extensions(Some(&folder));
    built(&other, of("b", &text(&[]), "default"), &ground);
    drop(other);
    assert_eq!(folder.files().len(), 4);
    let fewer = extensions(Some(&folder));
    built(
        &fewer,
        of("a", &text(&[style("dusk", 30)]), "default"),
        &ground,
    );
    drop(fewer);
    let files = folder.files();
    assert!(
        files.len() == 3 && !files.iter().any(|f| f.contains("night")),
        "{files:?}"
    );
}

/// What goes and what stays when a folder is tidied.
#[test]
fn only_light_that_no_longer_serves_is_removed() {
    let (folder, ground) = (Folder::new("tidy"), compiled(2.));
    let text = |map: &str| file("").replace(r#""map": "m""#, &format!(r#""map": "{map}""#));
    for map in ["old", "older", "new"] {
        let own = extensions(Some(&folder));
        own.state().library = Arc::new(set(&text(map)));
        own.extend("hl2", map, &mut ground.clone(), &models());
    }
    let path = |map: &str| {
        let files = folder.files();
        let own = files
            .iter()
            .find(|f| f.starts_with(&format!("hl2-{map}_ext")));
        own.map(|f| folder.0.join(f))
    };
    let age = |path: &PathBuf, days: u64| {
        let then = std::time::SystemTime::now() - Duration::from_hours(24 * days);
        let file = fs::File::options().append(true).open(path).unwrap();
        file.set_modified(then).unwrap();
    };
    let bytes = fs::read(path("new").unwrap()).unwrap();
    let own = |name: &str, bytes: &[u8], days: u64| {
        let path = folder.0.join(name);
        fs::write(&path, bytes).unwrap();
        age(&path, days);
    };
    let version = |by: i32| {
        let mut bytes = bytes.clone();
        bytes[8] = bytes[8].wrapping_add_signed(by as i8);
        bytes
    };
    // Not ours, by their endings, their marks or their place.
    own("notes.txt", &version(-1), 99);
    own(
        "photo.light",
        &[b"NOTLIGHT", &version(-1)[8..]].concat(),
        99,
    );
    fs::create_dir(folder.0.join("below")).unwrap();
    own("below/x.light", &bytes, 99);
    own("newer.light", &version(1), 99);
    own("writing.1.light-part", &bytes, 0);
    // Ours, and no longer of use.
    own("left.1.light-part", &bytes, 2);
    own("older-version.light", &version(-1), 0);
    let mut damaged = bytes.clone();
    damaged[30] ^= 0x10;
    own("damaged.light", &damaged, 0);
    age(&path("old").unwrap(), 29);
    age(&path("older").unwrap(), 31);
    let tidy = |limits: Limits, used: &str| {
        let store = Store::with(folder.0.clone(), limits);
        let used = Name {
            game: "hl2".into(),
            file: format!("{used}_ext"),
            ..Name::default()
        };
        store.tidy(crate::bake::Known {
            used: vec![used],
            ..Default::default()
        });
    };
    let all = Limits::default();
    tidy(all, "new");
    assert!(path("older").is_none() && path("old").is_some() && path("new").is_some());
    let rest = [
        "below",
        "newer.light",
        "notes.txt",
        "photo.light",
        "writing.1.light-part",
    ];
    let others = || {
        folder
            .files()
            .into_iter()
            .filter(|f| !f.starts_with("hl2-"))
            .collect::<Vec<_>>()
    };
    assert_eq!(others(), rest);
    // Above the limit the longest unused go first, and never the one in use.
    let few = Limits { bytes: 1, ..all };
    tidy(few, "old");
    assert!(path("new").is_none() && path("old").is_some());
    assert_eq!(others(), rest);
    assert!(folder.0.join("below/x.light").exists());
}

/// A folder that cannot be made or written is no error, and with no file for a map none is made.
#[test]
fn light_that_cannot_be_kept_is_baked_all_the_same() {
    let (folder, ground) = (Folder::new("none"), compiled(2.));
    let taken = folder.0.join("taken");
    fs::write(&taken, b"a file").unwrap();
    let own = extensions(None);
    own.keep_light_in(taken.join("light"));
    assert_eq!(built(&own, set(&file("")), &ground).1, [1, 1]);
    assert_eq!(built(&own, set(&file("")), &ground).1, [0, 0]);
    drop(own);
    let missing = folder.0.join("missing");
    let own = extensions(None);
    own.keep_light_in(missing.clone());
    let other = file("").replace(r#""map": "m""#, r#""map": "another""#);
    assert_eq!(built(&own, set(&other), &ground).1, [0, 0]);
    drop(own);
    assert!(!missing.exists());
}

/// What the brush commands write comes first among the files of a map, and has no style.
#[test]
fn the_light_of_a_style_with_its_own_sun_stays_whichever_file_has_the_style() {
    let (folder, ground) = (Folder::new("moved"), compiled(2.));
    let box_at = |x: i32| {
        format!(
            r#"[{{ "op": "add", "min": [{x}, -8, 0], "max": [{}, 8, 16], "material": "a/box" }}]"#,
            x + 16
        )
    };
    let edits = format!(
        r#"{{ "game": "hl2", "map": "m", "name": "edits", "brushes": {} }}"#,
        box_at(-64)
    );
    let style = format!(
        r#"{{ "game": "hl2", "map": "m", "brushes": {}, "styles": [{{ "style": "n", "sun": {{ "position": [180, 45] }} }}] }}"#,
        box_at(40)
    );
    let night = |maps: &[&str]| {
        let mut library = crate::Library::parse(crate::DESCRIPTORS, maps).unwrap();
        library.sources.folder = Some(("maps".into(), true));
        library.using("n").unwrap()
    };
    let first = extensions(Some(&folder));
    assert_eq!(built(&first, night(&[&style]), &ground).1[0], 2);
    drop(first);
    let both = [edits.as_str(), style.as_str()];
    let edited = extensions(Some(&folder));
    let made = built(&edited, night(&both), &ground).1[0];
    assert_eq!(made, 1, "that of the edits, and not the map again");
    drop(edited);
    assert_eq!(folder.files().len(), 3, "the map's and each file's");
    let again = extensions(Some(&folder));
    assert_eq!(built(&again, night(&both), &ground).1, [0, 0]);
}
