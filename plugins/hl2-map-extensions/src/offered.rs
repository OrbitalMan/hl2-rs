//! The running map's extension files as text a helper may read and edit
//! ([`hl2_ui::extensions::TextFiles`]): the files of the folder in use that are for this map, by
//! their names without the extension, its shared catalogs as `entities/<name>`, new ones too, and
//! the key reference. No other path is ever taken.
use crate::format::MapExtension;
use crate::{Library, MapExtensions};
use hl2_ui::extensions::TextFiles;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The read-only texts, by name, and where they lie in a checkout: the key reference and how
/// to edit a map file.
const READ_ONLY: [(&str, &str); 2] = [
    ("reference", "docs/map_ext.md"),
    ("guide", ".agents/skills/hl2-map-ext/SKILL.md"),
];
/// What the name of a catalog starts with, and the folder they are in.
const CATALOGS: &str = "entities";
const MAX_BYTES: usize = crate::live::MAX_FILE_BYTES as usize;

/// What may be edited now.
struct Offered {
    folder: PathBuf,
    game: String,
    map: String,
    /// The files by name; one that is not there yet is `None`.
    files: BTreeMap<String, Option<PathBuf>>,
}

/// The name of a catalog in `entities/<name>`, with or without its extension: small letters,
/// digits, dots, dashes and underscores alone, so that it is no path.
fn catalog(name: &str) -> Option<&str> {
    let own = name.strip_prefix(CATALOGS)?.strip_prefix('/')?;
    let bare = own.strip_suffix(".jsonc").or(own.strip_suffix(".json"));
    let own = bare.unwrap_or(own);
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c);
    let fits = own.len() <= 64 && own.starts_with(|c: char| c.is_ascii_alphanumeric());
    (fits && !own.ends_with('.') && own.chars().all(plain)).then_some(own)
}

/// `text` with the one place `old` stands in it replaced; `text` is that of the file `name`.
fn replaced(name: &str, text: &str, old: &str, new: &str) -> Result<String, String> {
    let found = text.matches(old).count();
    if old.is_empty() || found != 1 {
        return Err(format!(
            "`old` must stand once in {name}; it stands {found} times"
        ));
    }
    Ok(text.replacen(old, new, 1))
}

/// Puts `text` in the place of the file at once.
fn write(path: &Path, text: &str) -> Result<(), String> {
    let part = path.with_extension("part");
    std::fs::write(&part, text).map_err(|e| e.to_string())?;
    std::fs::rename(&part, path).map_err(|e| e.to_string())
}

fn small_enough(name: &str, text: &str) -> Result<(), String> {
    match text.len() > MAX_BYTES {
        true => Err(format!("{name} would be larger than {MAX_BYTES} bytes")),
        false => Ok(()),
    }
}

impl MapExtensions {
    /// The folder in use.
    fn folder(&self) -> Result<PathBuf, String> {
        let folder = self.state().folder.clone();
        folder.ok_or_else(|| "no map files in use; load a folder with `map_ext load`".to_owned())
    }

    /// The shared catalogs, as `entities/<name>`.
    fn catalogs(&self) -> Result<Vec<String>, String> {
        let entries = std::fs::read_dir(self.folder()?.join(CATALOGS));
        let entries = entries.map_err(|e| e.to_string())?;
        let stems = entries.filter_map(|entry| crate::json::stem(&entry.ok()?.path()));
        let mut names: Vec<String> = stems.map(|stem| format!("{CATALOGS}/{stem}")).collect();
        names.retain(|name| catalog(name).is_some());
        names.sort();
        Ok(names)
    }

    /// Edits or starts the catalog `stem`, if the folder's whole set holds with it.
    fn replace_catalog(&self, stem: &str, old: &str, new: &str) -> Result<(), String> {
        let folder = self.folder()?;
        let name = format!("{CATALOGS}/{stem}");
        let path = crate::json::file(&folder.join(CATALOGS), stem);
        let text = match path.exists() {
            true => {
                let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                replaced(&name, &text, old, new)?
            }
            false if old.is_empty() => new.to_owned(),
            false => return Err(format!("{name} is not there yet; give an empty `old`")),
        };
        small_enough(&name, &text)?;
        // Every map file, not only those in use: they share it.
        let set = crate::live::parse_folder(&folder, None, Some((&path, &text)));
        let checked = set.and_then(|library| {
            let state = self.state();
            state.check(&library.using(&state.library.style)?.maps)
        });
        checked.map_err(|e| format!("{e}; {name} is unchanged"))?;
        write(&path, &text)
    }

    fn offered(&self) -> Result<Offered, String> {
        let folder = self.folder()?;
        let (only, last) = {
            let state = self.state();
            (state.only.clone(), state.last.clone())
        };
        let (game, map) = last.ok_or("no map is loaded")?;
        let mut files = BTreeMap::new();
        let entries = std::fs::read_dir(folder.join("maps")).map_err(|e| e.to_string())?;
        for path in entries.filter_map(|entry| entry.ok().map(|e| e.path())) {
            let Some(name) = crate::json::stem(&path) else {
                continue;
            };
            if only.as_ref().is_some_and(|only| !only.contains(&name)) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let parsed = crate::json::parse::<MapExtension>(&text);
            if parsed.is_ok_and(|file| file.is_for(&game, &map)) {
                files.insert(name, Some(path));
            }
        }
        let usual = format!("{map}_ext").to_ascii_lowercase();
        if only.is_none() && !folder.join("maps").join(format!("{usual}.jsonc")).exists() {
            files.entry(usual).or_insert(None);
        }
        Ok(Offered {
            folder,
            game,
            map,
            files,
        })
    }

    /// The whole set as the folder would be with `text` as the file `name`.
    fn check_edit(&self, offered: &Offered, name: &str, text: &str) -> Result<(), String> {
        let file: MapExtension = crate::json::parse(text).map_err(|e| e.to_string())?;
        if !file.is_for(&offered.game, &offered.map) || file.stem() != name {
            return Err(format!(
                "`game`, `map` and `name` must stay those of {name} on {}/{}",
                offered.game, offered.map
            ));
        }
        let (mut state_library, surveys) = {
            let library = self.state().library.clone();
            (library.sources.clone(), library.catalog.surveys.clone())
        };
        state_library.maps.retain(|other| {
            !crate::json::parse::<MapExtension>(other).is_ok_and(|other| other.same_file(&file))
        });
        state_library.maps.push(text.to_owned());
        fn refs(texts: &[String]) -> Vec<&str> {
            texts.iter().map(String::as_str).collect()
        }
        let library = Library::parse_on(
            surveys,
            &refs(&state_library.descriptors),
            &refs(&state_library.maps),
        )?;
        let state = self.state();
        let library = library.using(&state.library.style)?;
        state.check(&library.maps)
    }
}

impl TextFiles for MapExtensions {
    fn list(&self) -> Result<Vec<String>, String> {
        let offered = self.offered()?;
        let mut names: Vec<String> = offered.files.into_keys().collect();
        names.extend(self.catalogs()?);
        let there = READ_ONLY
            .iter()
            .filter(|(_, path)| std::path::Path::new(path).is_file());
        names.extend(there.map(|(name, _)| (*name).to_owned()));
        Ok(names)
    }

    fn read(&self, name: &str) -> Result<String, String> {
        if let Some((_, path)) = READ_ONLY.iter().find(|(own, _)| *own == name) {
            return std::fs::read_to_string(path).map_err(|e| e.to_string());
        }
        if let Some(stem) = catalog(name) {
            let path = crate::json::file(&self.folder()?.join(CATALOGS), stem);
            return std::fs::read_to_string(path).map_err(|e| format!("{name}: {e}"));
        }
        let offered = self.offered()?;
        match offered.files.get(name) {
            Some(Some(path)) => std::fs::read_to_string(path).map_err(|e| e.to_string()),
            Some(None) => Ok(String::new()),
            None => Err(format!("{name} is not a file of this map")),
        }
    }

    fn offers(&self, name: &str) -> bool {
        catalog(name).is_some_and(|_| self.folder().is_ok())
            || self
                .list()
                .is_ok_and(|names| names.iter().any(|n| n == name))
    }

    fn replace(&self, name: &str, old: &str, new: &str) -> Result<String, String> {
        let done = format!("{name} is written. Run `map_ext reload` to see it.");
        if let Some(stem) = catalog(name) {
            return self.replace_catalog(stem, old, new).map(|()| done);
        }
        let offered = self.offered()?;
        let path = offered
            .files
            .get(name)
            .ok_or_else(|| format!("{name} is not a file of this map that can be edited"))?;
        let (path, text) = match path {
            Some(path) => {
                let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                (path.clone(), replaced(name, &text, old, new)?)
            }
            None if old.is_empty() => {
                let file = offered.folder.join("maps").join(format!("{name}.jsonc"));
                (file, new.to_owned())
            }
            None => return Err(format!("{name} is not there yet; give an empty `old`")),
        };
        small_enough(name, &text)?;
        self.check_edit(&offered, name, &text)
            .map_err(|e| format!("{e}; {name} is unchanged"))?;
        write(&path, &text).map(|()| done)
    }
}

impl std::fmt::Debug for MapExtensions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapExtensions").finish_non_exhaustive()
    }
}
