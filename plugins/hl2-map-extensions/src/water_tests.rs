use crate::MapExtensions;
use modkit_core::world_extension::WorldExtension;
use modkit_core::{Entity, World};

fn file(waters: &str) -> String {
    format!(
        r#"{{"game":"hl2","map":"m","circuits":{{"level":{{"on":false}}}},"waters":[{waters}]}}"#
    )
}

fn build(waters: &str) -> Result<World, String> {
    let extension = MapExtensions::parse(super::DESCRIPTORS, &[&file(waters)])?.dark();
    let mut world = World::default();
    extension.extend("hl2", "m", &mut world, &crate::NO_MODELS);
    Ok(world)
}

fn water(world: &World) -> &Entity {
    let (id, _) = world.moving_water().next().expect("water");
    &world.entities[id]
}

const POOL: &str = r#""water_id":"pool","water":"water.pool","min":[0,0,-64],"max":[128,256,0]"#;

#[test]
fn water_is_a_volume_with_a_surface_that_starts_at_its_level() {
    let world = build(&format!("{{{POOL},\"low\":-48,\"level\":-12,\"speed\":8}}")).unwrap();
    let entity = water(&world);
    assert_eq!(entity.get("targetname"), Some("pool"));
    // Where it starts is where it stands: three quarters of the way up.
    assert_eq!(entity.get("origin"), Some("64 128 -12"));
    assert_eq!(entity.get("startposition"), Some("0.75"));
    assert_eq!(entity.get("movedistance"), Some("48"));
    let (_, model) = world.moving_water().next().unwrap();
    assert_eq!((model.mins.z, model.maxs.z), (-64., 0.));
    let faces: Vec<_> = model
        .surfaces
        .iter()
        .map(|s| s.vertices[0].normal.z)
        .collect();
    assert_eq!(faces, [1., -1.], "seen from above and from below, no sides");
    let name = &model.surfaces[0].material;
    let look = modkit_core::look::of(name).unwrap();
    assert_eq!((look.fog, look.clarity), (Some([24, 120, 150]), Some(900.)));
}

#[test]
fn a_placed_water_changes_the_look_of_its_kind() {
    let world = build(&format!("{{{POOL},\"fog\":[1,2,3],\"waves\":0}}")).unwrap();
    let (_, model) = world.moving_water().next().unwrap();
    let look = modkit_core::look::of(&model.surfaces[1].material).unwrap();
    assert_eq!((look.fog, look.waves), (Some([1, 2, 3]), Some(0.)));
    assert_eq!(look.clarity, Some(900.), "the rest is its kind's");
    assert_eq!(water(&world).get("startposition"), Some("1"));
}

#[test]
fn a_circuit_raises_and_lowers_water() {
    let world = build(&format!("{{{POOL},\"low\":-32,\"circuit\":\"level\"}}")).unwrap();
    assert_eq!(water(&world).get("startposition"), Some("0"), "it is off");
    for (relay, output) in [
        ("level_on", "pool,Open,,0,-1"),
        ("level_off", "pool,Close,,0,-1"),
    ] {
        let named = |e: &&Entity| e.get("targetname") == Some(relay);
        let relay = world.entities.iter().find(named).unwrap();
        assert!(relay.properties.iter().any(|(_, value)| value == output));
    }
}

#[test]
fn what_cannot_be_water_is_refused() {
    for (keys, why) in [
        (r#","low":-80"#, "low -80 is not from -64 to 0"),
        (
            r#","low":-20,"level":-30"#,
            "level -30 is not from low -20 to 0",
        ),
        (r#","circuit":"other""#, "unknown circuit other"),
        (r#","circuit":"level""#, "nothing to move"),
        (r#","speed":0"#, "must be over 0"),
        (r#","clarity":0"#, "clarity 0"),
        (r#","colour":1"#, "unknown field"),
    ] {
        let error = build(&format!("{{{POOL}{keys}}}")).err();
        let error = error.unwrap_or_else(|| panic!("{keys} is taken"));
        assert!(error.contains(why), "{keys}: {error}");
    }
    let twice = build(&format!("{{{POOL}}},{{{POOL}}}")).err().unwrap();
    assert!(twice.contains("is there twice"), "{twice}");
    let unknown = POOL.replace("water.pool", "water.none");
    assert!(
        build(&format!("{{{unknown}}}"))
            .err()
            .unwrap()
            .contains("unknown water")
    );
}

#[test]
#[ignore = "needs the owned game"]
fn owned_kinds_of_water_name_installed_water() {
    let game = source_assets::install::discover().unwrap();
    let vfs = source_assets::vpk::Vfs::mount_game(&game, "hl2").unwrap();
    let catalog = crate::Catalog::parse(super::DESCRIPTORS).unwrap();
    let kinds = catalog.descriptors.values().filter_map(|d| match d {
        crate::format::Descriptor::Water(kit) => Some(kit),
        _ => None,
    });
    for (material, above) in kinds.flat_map(crate::water::WaterKit::materials) {
        let text = vfs.read(&format!("materials/{material}.vmt")).unwrap();
        let text = String::from_utf8(text.expect(material)).unwrap();
        let definition = source_assets::keyvalues::parse(&text).unwrap();
        let shader = definition[0].key.to_ascii_lowercase();
        assert!(shader.starts_with("water"), "{material}: {shader}");
        let text = text.to_ascii_lowercase();
        let under = text.contains("\"$abovewater\" 0") || text.contains("\"$abovewater\" \"0\"");
        assert_eq!(under, !above, "{material}");
    }
}
