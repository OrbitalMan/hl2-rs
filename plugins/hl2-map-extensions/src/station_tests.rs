//! The installed Station 02 for the tests that need it, read and built once for all of them.

use crate::{MapExtensions, NO_MODELS};
use modkit_core::{World, world_extension::WorldExtension};
use source_assets::{bsp::Bsp, install, vpk::Vfs};
use std::sync::LazyLock;

pub(crate) const STATION: &str = "d1_trainstation_02";

pub(crate) fn installed_files() -> &'static Vfs {
    static FILES: LazyLock<Vfs> =
        LazyLock::new(|| Vfs::mount_game(&install::discover().unwrap(), "hl2").unwrap());
    &FILES
}

/// The map as installed.
pub(crate) fn installed_station() -> &'static World {
    static WORLD: LazyLock<World> = LazyLock::new(|| {
        let map = installed_files().read(&format!("maps/{STATION}.bsp"));
        Bsp::parse(&map.unwrap().unwrap())
            .unwrap()
            .world(STATION)
            .unwrap()
    });
    &WORLD
}

/// The map with the built-in extensions; the light takes half a minute to bake.
pub(crate) fn extended_station() -> &'static World {
    static WORLD: LazyLock<World> = LazyLock::new(|| {
        let mut world = installed_station().clone();
        let extensions = MapExtensions::builtin().unwrap();
        extensions.extend("hl2", STATION, &mut world, &NO_MODELS);
        world
    });
    &WORLD
}

/// Neither the solid put under a doorway nor the walls of a cut show the bright flat texture of
/// a material that is not drawn.
#[test]
#[ignore = "needs the owned installation"]
fn owned_station_draws_nothing_of_hidden_materials() {
    let world = extended_station();
    let models = world.brush_models.iter().flat_map(|m| &m.surfaces);
    let drawn = world.surfaces.iter().chain(models);
    let hidden = drawn.filter(|s| !hl2_map_edit::brush::is_shown(&s.material));
    let hidden: Vec<_> = hidden
        .map(|s| (&s.material, s.vertices[0].position))
        .collect();
    assert!(hidden.is_empty(), "{hidden:?}");
}
