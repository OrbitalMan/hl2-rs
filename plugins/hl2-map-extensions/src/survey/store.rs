//! Where surveys of maps are kept, and what was measured besides: the generator's file
//! `<map>.json`, and `<map>.measured.json` with what somebody looked at or measured because that
//! did not say it. The generator never writes the second one, and whoever reads a survey gets
//! both as one.

use super::{Building, Facade, Found, Survey};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// The folder of surveys in a folder of map files.
pub const KEPT: &str = "map-templates";
/// That of the plugin, from a checkout's root.
pub const FOLDER: &str = "plugins/hl2-map-extensions/map-templates";

/// The surveys built into the plugin: game, map, the generator's text and what was measured besides.
const BUILT_IN: &[[&str; 4]] = &[[
    "hl2",
    "d1_trainstation_02",
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/map-templates/hl2/d1_trainstation_02.json"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/map-templates/hl2/d1_trainstation_02.measured.json"
    )),
]];

/// The file the generator keeps a map's survey in.
pub fn file(folder: &Path, game: &str, map: &str) -> PathBuf {
    folder.join(game).join(format!("{map}.json"))
}

fn beside(folder: &Path, game: &str, map: &str) -> PathBuf {
    folder.join(game).join(format!("{map}.measured.json"))
}

/// What was measured on a map besides its survey.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Measured {
    /// Where a wall of the survey stands, if not as the generator says.
    #[serde(default)]
    pub walls: Vec<On<Stands>>,
    /// Walls the generator leaves out.
    #[serde(default)]
    pub buildings: Vec<Building>,
    /// Openings it does not find, or is not certain of.
    #[serde(default)]
    pub openings: Vec<On<Found>>,
    /// Anything else worth knowing of a wall: what stands behind it, under it or in the way.
    #[serde(default)]
    pub notes: Vec<On<Note>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct On<T> {
    pub facade: String,
    #[serde(flatten)]
    pub what: T,
}

/// A wall's line, in the coordinates of its building in the survey.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Stands {
    pub corner: [f32; 3],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Note {
    pub note: String,
}

/// The items of a JSON list, one to a line, so that a search finds each whole.
pub(super) fn lines<T: Serialize>(items: &[T]) -> serde_json::Result<String> {
    let items = items.iter().map(serde_json::to_string);
    let items = items.collect::<serde_json::Result<Vec<_>>>()?;
    Ok(match items.is_empty() {
        true => "[]".to_owned(),
        false => format!("[\n{}\n]", items.join(",\n")),
    })
}

/// Puts `text` in the place of the file at once: another game or command may read or write it.
pub(super) fn write(path: &Path, text: &str) -> Result<(), String> {
    let all = || {
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        let own = (std::process::id(), std::thread::current().id());
        let part = path.with_extension(format!("{own:?}.part"));
        std::fs::write(&part, text)?;
        std::fs::rename(&part, path)
    };
    all().map_err(|e| format!("{}: {e}", path.display()))
}

impl Measured {
    /// What is kept in `folder`, or built in, for a map.
    pub fn of(folder: &Path, game: &str, map: &str) -> Result<Self, String> {
        let own = built_in(game, map).map(|[.., own]| *own);
        Ok(kept(Some(&beside(folder, game, map)), own)?.unwrap_or_default())
    }

    fn save(&self, folder: &Path, game: &str, map: &str) -> Result<(), String> {
        let text = || {
            let [walls, buildings] = [lines(&self.walls)?, lines(&self.buildings)?];
            let [openings, notes] = [lines(&self.openings)?, lines(&self.notes)?];
            Ok::<_, serde_json::Error>(format!(
                "{{\n\"walls\": {walls},\n\"buildings\": {buildings},\n\"openings\": {openings},\n\"notes\": {notes}\n}}\n"
            ))
        };
        let text = text().map_err(|e| e.to_string())?;
        write(&beside(folder, game, map), &text)
    }

    /// Takes in a wall, in place of what is known of it.
    pub fn wall(&mut self, building: Building) {
        let id = building.building_id.clone();
        self.buildings.retain(|b| b.building_id != id);
        self.buildings.push(building);
        self.buildings
            .sort_by(|a, b| a.building_id.cmp(&b.building_id));
    }

    fn opening(&mut self, facade: &str, found: Found) {
        let same = |on: &On<Found>| on.facade == facade && on.what.id == found.id;
        self.openings.retain(|on| !same(on));
        self.openings.push(On {
            facade: facade.to_owned(),
            what: found,
        });
        let key = |on: &On<Found>| (on.facade.clone(), on.what.id.clone());
        self.openings.sort_by_key(key);
    }
}

/// How the words that record something go.
const RECORD: &str = "confirm <facade> <opening>, add <facade> <window|door> <x,y,width,height> [arched], note <facade> <text>";

/// Keeps what the words say was looked at or measured on a map: `confirm` an opening that is only
/// likely, `add` one that is missing or has wrong numbers, or `note` something else of a facade. `survey` is all that is
/// known so far.
pub fn record(
    (folder, game, map): (&Path, &str, &str),
    survey: &Survey,
    words: &[String],
) -> Result<String, String> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let [op, facade, rest @ ..] = words.as_slice() else {
        return Err(RECORD.into());
    };
    let (_, on) = survey.facade(facade)?;
    let id = &on.facade_id;
    let mut own = Measured::of(folder, game, map)?;
    let said = match (*op, rest) {
        ("confirm", [opening]) => {
            let found = on.opening(opening)?;
            let sure = Found {
                certain: true,
                from: format!("{}, looked at", found.from),
                ..found.clone()
            };
            own.opening(id, sure);
            format!("{opening} of {id} is certain")
        }
        ("add", [what @ ("window" | "door"), at, arched @ ..])
            if matches!(arched, [] | ["arched"]) =>
        {
            let at: Vec<f32> = at.split(',').filter_map(|n| n.parse().ok()).collect();
            let [x, y, width, height] = at[..] else {
                return Err(RECORD.into());
            };
            let on_it = x >= 0. && y >= 0. && x + width <= on.width && y + height <= on.height;
            if !(on_it && width > 0. && height > 0.) {
                let (w, h) = (on.width, on.height);
                return Err(format!("that is not on {id}, {w} wide and {h} high"));
            }
            let mut found = Found {
                arched: !arched.is_empty(),
                ..Found::at(what, [x, y, width, height], "measured besides".into())
            };
            // Map files name it by the id it has.
            if let Some(known) = on.same_place(&found) {
                found.id.clone_from(&known.id);
            }
            let said = format!("{id} has {}", found.id);
            own.opening(id, found);
            said
        }
        ("note", text) if !text.is_empty() => {
            let note = On {
                facade: id.clone(),
                what: Note {
                    note: text.join(" "),
                },
            };
            if !own.notes.contains(&note) {
                own.notes.push(note);
            }
            format!("noted of {id}")
        }
        _ => return Err(RECORD.into()),
    };
    own.save(folder, game, map)?;
    Ok(format!(
        "{said}: kept in {}",
        beside(folder, game, map).display()
    ))
}

/// Keeps a wall the survey does not have.
pub fn record_wall(
    (folder, game, map): (&Path, &str, &str),
    building: Building,
) -> Result<String, String> {
    let mut own = Measured::of(folder, game, map)?;
    let id = building.building_id.clone();
    own.wall(building);
    own.save(folder, game, map)?;
    Ok(format!(
        "{id} is kept in {}",
        beside(folder, game, map).display()
    ))
}

fn built_in(game: &str, map: &str) -> Option<&'static [&'static str; 4]> {
    let same =
        |[g, m, ..]: &&[&str; 4]| g.eq_ignore_ascii_case(game) && m.eq_ignore_ascii_case(map);
    BUILT_IN.iter().find(same)
}

/// A file of `map-templates`: the one at `path` if it is there, else the text built in. The only
/// place that chooses between them, so that a folder without one of the two files still has what
/// is built in. One that is there but cannot be read is an error: written again from what is
/// built in, it would lose what somebody kept in it.
fn kept<T: serde::de::DeserializeOwned>(
    path: Option<&Path>,
    built_in: Option<&str>,
) -> Result<Option<T>, String> {
    let read = |text: &str| serde_json::from_str(text).map_err(|e| e.to_string());
    if let Some(path) = path {
        let named = |e: String| format!("{}: {e}", path.display());
        match std::fs::read_to_string(path) {
            Ok(text) => return read(&text).map(Some).map_err(named),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(named(e.to_string())),
            Err(_) => {}
        }
    }
    built_in.map(read).transpose()
}

/// The generator's survey kept in `folder`, or built in, without what was measured besides.
#[cfg(any(test, feature = "survey"))]
pub(crate) fn generated(folder: &Path, game: &str, map: &str) -> Result<Option<Survey>, String> {
    let own = built_in(game, map).map(|[_, _, text, _]| *text);
    kept(Some(&file(folder, game, map)), own)
}

impl Survey {
    /// With what was measured besides.
    pub fn with(mut self, own: Measured) -> Self {
        let known = |s: &Self, id: &str| s.facade(id).is_ok();
        for mut building in own.buildings {
            building.facades.retain(|f| !known(&self, &f.facade_id));
            if !building.facades.is_empty() {
                self.buildings.push(building);
            }
        }
        let mut lost = Vec::new();
        for On { facade, what } in own.walls {
            match self.facade_mut(&facade) {
                Some(f) => (f.corner, f.profile) = (what.corner, what.profile),
                None => lost.push(facade),
            }
        }
        for On { facade, what } in own.openings {
            match self.facade_mut(&facade) {
                Some(f) => {
                    // The generator may find it a little elsewhere now, under another id.
                    let same = f.same_place(&what).map(|o| o.id.clone());
                    let same = |o: &Found| o.id == what.id || Some(&o.id) == same.as_ref();
                    f.openings.retain(|o| !same(o));
                    f.openings.push(what);
                    super::in_order(&mut f.openings);
                }
                None => lost.push(facade),
            }
        }
        for On { facade, what } in own.notes {
            match self.facade_mut(&facade) {
                Some(f) => f.notes.push(what.note),
                None => lost.push(facade),
            }
        }
        lost.dedup();
        let lost = lost.into_iter();
        let lost = lost.map(|id| format!("something was measured on {id}, which is not there now"));
        self.notes.extend(lost);
        self
    }

    fn facade_mut(&mut self, id: &str) -> Option<&mut Facade> {
        let mut all = self.buildings.iter_mut().flat_map(|b| &mut b.facades);
        all.find(|f| f.facade_id == id)
    }

    /// A facade by its id, or by `building_id/facade_id`.
    pub fn facade(&self, id: &str) -> Result<(&Building, &Facade), String> {
        let (building, facade) = match id.split_once('/') {
            Some((building, facade)) => (Some(building), facade),
            None => (None, id),
        };
        let mut all = self.all();
        let found = all.find(|(b, f)| {
            f.facade_id == facade && building.is_none_or(|own| own == b.building_id)
        });
        found.ok_or_else(|| format!("the template of {} has no facade {id}", self.map))
    }

    /// The facade whose wall a place of the map is on, seen along `out`, with somewhere to spare.
    pub(crate) fn on(&self, place: Vec3, out: Vec3) -> Option<(&Building, &Facade)> {
        const OFF: f32 = 4.;
        let same = |(b, f): &(&Building, &Facade)| {
            b.standing(f).out.dot(out) > 0.99 && b.distance(f, place) < OFF
        };
        let near = |a: &(&Building, &Facade), b: &(&Building, &Facade)| {
            let of = |(b, f): &(&Building, &Facade)| b.distance(f, place);
            of(a).total_cmp(&of(b))
        };
        self.all().filter(same).min_by(near)
    }
}

impl Survey {
    /// The opening a place of the map is on, seen along `out`. What fills it may stand out of the
    /// wall, as a door does that is a panel on it.
    #[cfg(any(test, feature = "bevy"))]
    pub(crate) fn opening_at(
        &self,
        place: Vec3,
        out: Vec3,
    ) -> Option<(&Building, &Facade, &Found)> {
        const PROUD: f32 = 16.;
        self.all().find_map(|(b, f)| {
            let at = b.standing(f);
            let from = place - at.corner;
            let (x, y, off) = (from.dot(at.right), from.z, from.dot(at.out));
            let faces = at.out.dot(out) > 0.99 && off.abs() < PROUD;
            let on = |o: &&Found| {
                let across = (o.x..=o.x + o.width).contains(&x);
                faces && across && (o.y..=o.y + o.height).contains(&y)
            };
            f.openings.iter().find(on).map(|o| (b, f, o))
        })
    }
}

impl Facade {
    /// The opening of the same kind that is mostly where `new` is.
    fn same_place(&self, new: &Found) -> Option<&Found> {
        let shared = |o: &Found| {
            let wide = (o.x + o.width).min(new.x + new.width) - o.x.max(new.x);
            let high = (o.y + o.height).min(new.y + new.height) - o.y.max(new.y);
            wide.max(0.) * high.max(0.)
        };
        let mostly = |o: &&Found| {
            let least = (o.width * o.height).min(new.width * new.height);
            o.what == new.what && shared(o) > least / 2.
        };
        let same = self.openings.iter().filter(mostly);
        same.max_by(|a, b| shared(a).total_cmp(&shared(b)))
    }

    /// An opening by its id.
    pub fn opening(&self, id: &str) -> Result<&Found, String> {
        let found = self.openings.iter().find(|f| f.id == id);
        found.ok_or_else(|| {
            let ids: Vec<&str> = self.openings.iter().map(|f| f.id.as_str()).collect();
            let ids = ids.join(", ");
            format!("{} has no opening {id}; it has: {ids}", self.facade_id)
        })
    }
}

type Known = BTreeMap<(String, String), Option<Arc<Survey>>>;

/// The surveys a set of map files takes its walls from: those of its folder, else those built in.
/// Each is read when a file first asks for it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Surveys {
    folder: Option<PathBuf>,
    read: Arc<Mutex<Known>>,
}

impl Surveys {
    /// Those beside the `maps/` of `folder`.
    pub fn beside(folder: &Path) -> Self {
        Self {
            folder: Some(folder.join(KEPT)),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub fn just(survey: Survey, game: &str) -> Self {
        let key = (game.to_owned(), survey.map.clone());
        let known = BTreeMap::from([(key, Some(Arc::new(survey)))]);
        Self {
            folder: None,
            read: Arc::new(Mutex::new(known)),
        }
    }

    pub fn of(&self, game: &str, map: &str) -> Result<Option<Arc<Survey>>, String> {
        let key = (game.to_ascii_lowercase(), map.to_ascii_lowercase());
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = read.get(&key) {
            return Ok(known.clone());
        }
        let [game, map] = [&key.0, &key.1];
        let folder = self.folder.as_deref();
        let texts = built_in(game, map).map(|[_, _, text, own]| (*text, *own));
        let path = folder.map(|folder| file(folder, game, map));
        let survey: Option<Survey> = kept(path.as_deref(), texts.map(|t| t.0))?;
        let path = folder.map(|folder| beside(folder, game, map));
        let measured: Option<Measured> = kept(path.as_deref(), texts.map(|t| t.1))?;
        let own = survey.map(|s| Arc::new(s.with(measured.unwrap_or_default())));
        read.insert(key, own.clone());
        Ok(own)
    }
}
