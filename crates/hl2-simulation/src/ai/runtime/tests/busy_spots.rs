//! Which spots an act-busy goal has an NPC look for (`actbusy_host::HintSearch`).
use super::{entity, player_at, run, Rig};
use crate::ai::actbusy::parse_busy_anims;
use crate::ai::runtime::AiRuntime;
use crate::entities::Scene;
use crate::npc::Controller;
use crate::physics::Physics;
use modkit_core::animation::{self, Sequence};
use modkit_core::{ModelInstance, World};
use std::collections::BTreeMap;

/// A citizen whose model has the `activities`, a goal and a spot to stand at like a guard.
fn beside_a_post(activities: &[&str]) -> Rig {
    let citizen = animation::Rig {
        sequences: (activities.iter())
            .map(|activity| Sequence::new(&activity.to_lowercase(), activity, 1, 0))
            .collect(),
        ..Default::default()
    };
    let world = World {
        brushes: vec![modkit_core::Brush::cuboid(
            glam::Vec3::new(-256., -256., -16.),
            glam::Vec3::new(256., 256., 0.),
            1,
        )],
        entities: vec![
            entity(&[("classname", "npc_citizen"), ("targetname", "citizen")]),
            entity(&[
                ("classname", "ai_goal_actbusy"),
                ("actor", "citizen"),
                ("StartActive", "1"),
                ("busysearchrange", "9999"),
            ]),
            entity(&[
                ("classname", "info_node_hint"),
                ("origin", "100 0 0"),
                ("hinttype", "12"),
                ("hintactivity", "ACT_BUSY_STAND"),
                ("OnNPCStoppedUsing", "free,Trigger,,0,-1"),
            ]),
        ],
        model_instances: vec![ModelInstance {
            model: "citizen.mdl".into(),
            kind: "npc_citizen".into(),
            entity: Some(0),
            scale: 1.,
            ..Default::default()
        }],
        rigs: BTreeMap::from([("citizen.mdl#0".into(), citizen)]),
        ..Default::default()
    };
    let mut ai = AiRuntime::new(&world, None);
    ai.enabled = true;
    ai.busy_anims =
        parse_busy_anims(r#""ActBusy.txt" { "ACT_BUSY_STAND" { "busy_anim" "ACT_BUSY_STAND" } }"#);
    let mut controller = Controller::new(None, Default::default());
    let ground = crate::npc::ground_for_hull(crate::ai_hull::HullType::Human, 1., 18., 1.).unwrap();
    controller
        .register_ai_actor(
            0,
            1.,
            ground,
            crate::npc::tests::named_locomotion("walk_all"),
        )
        .unwrap();
    let mut r = Rig {
        scene: Scene::new(&world),
        physics: Physics::new(&world),
        controller,
        world,
        ai,
    };
    // He looks for a spot once he has stood about for a while.
    for _ in 0..1500 {
        run(&mut r, 1, player_at(-3000.));
        let busy = r.ai.actors.get_mut(&0).unwrap().class.actbusy_mut();
        if busy.unwrap().running {
            break;
        }
    }
    r
}

/// How many things with `what` in their name the map asked for in vain.
fn lacks(r: &Rig, what: &str) -> usize {
    let asked = r.scene.diagnostics.unsupported.keys();
    asked.filter(|name| name.contains(what)).count()
}

#[test]
fn nobody_goes_to_a_spot_without_having_its_animation() {
    // d1_trainstation_02's plaza: posts of the cops stand among the citizens' benches.
    let mut r = beside_a_post(&["ACT_IDLE"]);
    let busy = r.ai.actors.get_mut(&0).unwrap().class.actbusy_mut();
    let busy = busy.unwrap();
    assert!(busy.enabled && busy.hint.is_none(), "{busy:?}");
    let mut r = beside_a_post(&["ACT_IDLE", "ACT_BUSY_STAND"]);
    let busy = r.ai.actors.get_mut(&0).unwrap().class.actbusy_mut();
    let hint = busy.unwrap().hint.as_ref().map(|hint| hint.entity);
    assert_eq!(hint, Some(2));
}

#[test]
fn who_dies_or_is_removed_leaves_his_spot_to_others() {
    let mut r = beside_a_post(&["ACT_IDLE", "ACT_BUSY_STAND"]);
    run(&mut r, 20, player_at(-3000.));
    r.ai.rally_locks.insert(1, 0);
    assert_eq!(r.ai.hint_locks.get(&2), Some(&0));
    let told = r.scene.diagnostics.outputs_fired;
    r.scene.states[0].killed = true;
    run(&mut r, 3, player_at(-3000.));
    assert!(r.ai.hint_locks.is_empty() && r.ai.rally_locks.is_empty());
    assert_eq!(r.scene.diagnostics.outputs_fired, told + 1);
}

#[test]
fn a_scene_asks_an_npc_without_a_weapon_for_nothing() {
    let armed = [("additionalequipment", "weapon_smg1")];
    for (settings, asked) in [(&[][..], 0), (&armed[..], 1)] {
        let mut r = super::npc_rig("npc_citizen", settings);
        let order = "ai_holster".to_owned();
        (r.scene.ai_inputs).push((0, order, String::new(), usize::MAX));
        run(&mut r, 2, player_at(-3000.));
        assert_eq!(lacks(&r, "actor-event:Generic"), asked);
    }
}

#[test]
fn birds_fly_to_a_place_only_while_it_is_switched_on() {
    let mut r = super::npc_rig("npc_crow", &[]);
    let place = |disabled| {
        entity(&[
            ("classname", "info_node_air_hint"),
            ("hinttype", "700"),
            ("StartHintDisabled", disabled),
        ])
    };
    r.world.entities.extend([place("0"), place("1")]);
    r.scene = Scene::new(&r.world);
    r.ai = AiRuntime::new(&r.world, None);
    r.ai.enabled = true;
    let open = |r: &Rig| -> Vec<usize> {
        let places = r.ai.bird_hints.iter().filter(|h| !h.disabled);
        places.map(|h| h.entity).collect()
    };
    assert_eq!(open(&r), [1]);
    for (place, order) in [(1, "disablehint"), (2, "enablehint")] {
        (r.scene.ai_inputs).push((place, order.to_owned(), String::new(), usize::MAX));
    }
    run(&mut r, 2, player_at(-3000.));
    assert_eq!(open(&r), [2]);
    assert_eq!(lacks(&r, "Hint"), 0);
}

#[test]
fn leaving_via_goal_input_skips_cooled_down_exit_hint() {
    use modkit_core::Brush;

    // Floor connecting the citizen at (0, 0, 0) to exit #3 at (200, 0, 0), while exit #2 at
    // (200, 0, 128) floats in mid-air with no supporting floor so pathing to #2 fails and cools
    // it down.
    let world = World {
        brushes: vec![Brush::cuboid(
            glam::Vec3::new(-64., -64., -16.),
            glam::Vec3::new(264., 64., 0.),
            1,
        )],
        entities: vec![
            entity(&[
                ("classname", "npc_citizen"),
                ("targetname", "citizen"),
                ("origin", "0 0 0"),
            ]),
            entity(&[
                ("classname", "ai_goal_actbusy_queue"),
                ("actor", "citizen"),
                ("busysearchrange", "9999"),
            ]),
            entity(&[
                ("classname", "info_node_hint"),
                ("origin", "200 0 128"),
                ("hinttype", "903"),
            ]),
            entity(&[
                ("classname", "info_node_hint"),
                ("origin", "200 0 0"),
                ("hinttype", "903"),
                ("StartHintDisabled", "1"),
            ]),
        ],
        ..Default::default()
    };
    let mut ai = AiRuntime::new(&world, None);
    ai.enabled = true;
    let mut controller = Controller::new(None, Default::default());
    let ground = crate::npc::ground_for_hull(crate::ai_hull::HullType::Human, 1., 18., 1.).unwrap();
    controller
        .register_ai_actor(
            0,
            1.,
            ground,
            crate::npc::tests::named_locomotion("walk_all"),
        )
        .unwrap();
    let mut r = Rig {
        scene: Scene::new(&world),
        physics: Physics::new(&world),
        controller,
        world,
        ai,
    };
    r.scene.ai_inputs.push((
        1,
        "forcethisnpctoleave".into(),
        "citizen".into(),
        usize::MAX,
    ));
    // First search offers only exit #2, which fails pathing and cools down for 30 s.
    run(&mut r, 10, player_at(-3000.));
    let busy =
        r.ai.actors
            .get_mut(&0)
            .unwrap()
            .class
            .actbusy_mut()
            .unwrap();
    assert!(busy.hint_unreachable(2, r.scene.time), "{busy:?}");
    // Enable reachable exit #3; once `next_search` passes (still within the 30 s cooldown),
    // offer skips cooled-down #2 and picks #3.
    r.scene
        .ai_inputs
        .push((3, "enablehint".into(), String::new(), usize::MAX));
    r.scene.time = 21.0;
    run(&mut r, 10, player_at(-3000.));
    let busy =
        r.ai.actors
            .get_mut(&0)
            .unwrap()
            .class
            .actbusy_mut()
            .unwrap();
    assert!(busy.leaving, "{busy:?}");
    assert_eq!(busy.hint.as_ref().map(|h| h.entity), Some(3), "{busy:?}");
}
