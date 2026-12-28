//! Writes the template of an installed map, or uses the one that is there, and tells a part of
//! it: the nearest facade to a place, or a facade or building by its id.
use hl2_map_extensions::survey::installed;
use source_assets::{install, vpk::Vfs};
use std::path::Path;

const USAGE: &str = "map_template <map> [<facade_id>|<building_id>|<x,y,z>]";

fn main() -> Result<(), String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let (map, what) = match words.as_slice() {
        [map] => (map, None),
        [map, what] => (map, Some(what)),
        _ => return Err(USAGE.into()),
    };
    let root = install::discover().map_err(|e| e.to_string())?;
    let game = install::game_for_map(&root, map, None);
    let game = game.ok_or_else(|| format!("{map} is not installed"))?;
    let vfs = Vfs::mount_game(&root, &game).map_err(|e| e.to_string())?;
    let folder = Path::new(installed::FOLDER);
    let (survey, _) = installed::of(&vfs, folder, (&game, map))?;
    let file = installed::file(folder, &game, map);
    let file = file.display().to_string();
    let lines = match what {
        Some(what) => survey.asked(&file, what, None)?,
        None => survey.outline(&file),
    };
    lines.iter().for_each(|line| println!("{line}"));
    Ok(())
}
