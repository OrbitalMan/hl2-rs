//! The demo's map file, and what it needs: a set borrowed and given back, a model of the sky that
//! keeps its name, and that the plan which plays it names only what the file has.

use crate::command::{Op, parse};
use crate::{MapExtensions, NO_MODELS};
use glam::Vec3;
use modkit_core::world_extension::WorldExtension;
use modkit_core::{BackgroundCamera, World};

const DEMO: &str = include_str!("../demo/maps/d1_trainstation_02_ext.jsonc");
const PLAN: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../cfg/demo_campaign.json"
));
const SKY: &str = r#"{ "game": "hl2", "map": "m", "entities": [{ "op": "add", "in": "sky",
    "class": "CLASS", "model": "models/a.mdl", "origin": [160, 0, 0],
    "keys": { "targetname": "far", "modelscale": "2" } }] }"#;

fn world() -> World {
    World {
        background_camera: Some(BackgroundCamera {
            origin: Vec3::new(1000., 0., 0.),
            scale: 16.,
        }),
        ..World::default()
    }
}

#[test]
fn a_prop_of_the_sky_is_small_and_keeps_its_name() {
    let text = SKY.replace("CLASS", "prop_dynamic");
    let extensions = MapExtensions::parse(&[], &[&text]).unwrap();
    let mut shown = world();
    extensions.extend("hl2", "m", &mut shown, &NO_MODELS);
    let [far] = &shown.entities[..] else {
        panic!("{:?}", shown.entities);
    };
    assert_eq!(far.get("targetname"), Some("far"));
    assert_eq!(far.get("modelscale"), Some("0.125"));
    assert_eq!(far.origin(), Vec3::new(1010., 0., 0.));
    assert_eq!(shown.background_entities, [0]);

    let mut plain = World::default();
    extensions.extend("hl2", "m", &mut plain, &NO_MODELS);
    assert!(plain.entities.is_empty(), "there is no sky to be in");
    let text = SKY.replace("CLASS", "npc_barney");
    if let Ok(refused) = MapExtensions::parse(&[], &[&text]) {
        let mut shown = world();
        refused.extend("hl2", "m", &mut shown, &NO_MODELS);
        assert!(shown.entities.is_empty(), "only a prop stands in the sky");
    }
}

#[test]
fn a_borrowed_file_goes_back_to_what_was_in_use() {
    let words = |line: &str| line.split(' ').map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(
        parse(&words("borrow a.jsonc clear")),
        Some(Op::Borrow("a.jsonc".into(), Some("clear".into())))
    );
    assert_eq!(parse(&words("return")), Some(Op::Return));

    let map = |name: &str| {
        format!(
            r#"{{ "game": "hl2", "map": "m", "entities": [{{ "op": "add", "class": "info_target",
            "origin": [0, 0, 0], "keys": {{ "targetname": "{name}" }} }}] }}"#
        )
    };
    let root = crate::live_tests::folder("borrow", &[], &[("m_ext.jsonc", &map("lent"))]);
    let file = root.join("maps/m_ext.jsonc");
    let extensions = MapExtensions::parse(&[], &[&map("own")]).unwrap();
    let shown = || {
        let mut world = World::default();
        extensions.extend("hl2", "m", &mut world, &NO_MODELS);
        world.entities[0].get("targetname").unwrap().to_owned()
    };
    assert!(!extensions.give_back(), "nothing is borrowed");
    for _ in 0..2 {
        extensions.borrow_set(file.to_str().unwrap(), None).unwrap();
        assert_eq!(shown(), "lent");
    }
    assert!(extensions.give_back());
    assert_eq!(shown(), "own");
    assert!(!extensions.give_back());
    std::fs::remove_dir_all(root).unwrap();
}

/// The entity names that the plan's console lines send inputs to.
fn fired(plan: &str) -> Vec<&str> {
    let names = plan.split("ent_fire ").skip(1);
    names.filter_map(|rest| rest.split(' ').next()).collect()
}

#[test]
fn the_demo_plan_names_only_what_its_map_file_has() {
    MapExtensions::parse(crate::DESCRIPTORS, &[DEMO]).unwrap();
    // Made by the plan itself, named after the buildings and fixtures of the file, or the
    // station map's own Breen (killed on start so his breencast stays out of the opening).
    let made = [
        "breen",
        "demo_barney_loft",
        "demo_raid",
        "demo_raid*",
        "demo_raid_more",
        "npc_metropolice",
        "stairs_door_0",
        "shaft_demo.lever_0_button",
        "loft_demo.stand_*",
        "loft_door_0_0",
        "balcony_0",
    ];
    let circuit = |name: &str| {
        let name = name.strip_suffix("_on").or(name.strip_suffix("_off"));
        name.is_some_and(|c| DEMO.contains(&format!("\"{c}\": {{ \"on\":")))
    };
    let names = fired(PLAN);
    assert!(names.len() > 20);
    for name in names {
        let placed = DEMO.contains(&format!("\"targetname\": \"{name}\""));
        assert!(placed || circuit(name) || made.contains(&name), "{name}");
    }
}
