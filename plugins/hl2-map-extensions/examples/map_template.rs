//! Writes the template of an installed map, or uses the one that is there, and tells a part of
//! it: the nearest facade to a place, or a facade or building by its id. It also keeps what was
//! looked at or measured besides.
use hl2_map_extensions::survey::{installed, store};
use source_assets::{install, vpk::Vfs};
use std::path::Path;

const USAGE: &str = "map_template <map> [<facade_id>|<building_id>|<x,y,z>|anew]
map_template <map> confirm <facade_id> <opening_id>
map_template <map> add <facade_id> <window|door> <x,y,width,height> [arched]
map_template <map> note <facade_id> <text>";

fn main() -> Result<(), String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let (map, what) = words.split_first().ok_or(USAGE)?;
    let root = install::discover().map_err(|e| e.to_string())?;
    let game = install::game_for_map(&root, map, None);
    let game = game.ok_or_else(|| format!("{map} is not installed"))?;
    let vfs = Vfs::mount_game(&root, &game).map_err(|e| e.to_string())?;
    let folder = Path::new(store::FOLDER);
    let anew = what == ["anew"];
    let survey = installed::of(&vfs, folder, (&game, map), anew)?;
    let file = store::file(folder, &game, map).display().to_string();
    let lines = match what {
        [] => survey.outline(&file),
        [_] if anew => survey.outline(&file),
        [what] => survey.asked(&file, what, None)?,
        words => vec![store::record((folder, &game, map), &survey, words)?],
    };
    lines.iter().for_each(|line| println!("{line}"));
    Ok(())
}
