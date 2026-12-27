//! Whom a scripted_sequence takes (SDK scripted.cpp FindScriptEntity, CanPlaySequence).
use super::*;
use crate::ai::state::NpcState;
use crate::entities::script_search::Mind;

/// A script of `keys` at the origin, two citizens named guy at 100 and 300 units, and a cop.
fn world(keys: &[(&str, &str)]) -> World {
    let person = |class, name, origin| entity(class, name, &[("origin", origin)]);
    World {
        entities: vec![
            entity("scripted_sequence", "act", keys),
            person("npc_citizen", "guy", "100 0 0"),
            person("npc_citizen", "guy", "300 0 0"),
            person("npc_metropolice", "", "50 0 0"),
        ],
        ..Default::default()
    }
}

fn taken(keys: &[(&str, &str)], minds: &[(usize, NpcState)]) -> Option<usize> {
    let world = world(keys);
    let mut scene = Scene::new(&world);
    for &(id, state) in minds {
        scene.states[id].mind = Mind::of(state, state);
    }
    scene.find_script_actor(&world, 0)
}

#[test]
fn a_script_takes_its_actor_only_within_its_radius() {
    let guy = ("m_iszEntity", "guy");
    assert_eq!(taken(&[guy], &[]), Some(1));
    assert_eq!(taken(&[guy, ("m_flRadius", "0")], &[]), Some(1));
    assert_eq!(taken(&[guy, ("m_flRadius", "101")], &[]), Some(1));
    assert_eq!(taken(&[guy, ("m_flRadius", "99")], &[]), None);
    assert_eq!(taken(&[("m_iszEntity", "GU*")], &[]), Some(1));
    let cop = ("m_iszEntity", "npc_metropolice");
    assert_eq!(taken(&[cop, ("m_flRadius", "60")], &[]), Some(3));
}

#[test]
fn a_script_leaves_who_fights_unless_it_overrides_that() {
    use NpcState::{Alert, Combat};
    let guy = ("m_iszEntity", "guy");
    assert_eq!(taken(&[guy], &[(1, Combat)]), Some(2));
    assert_eq!(taken(&[guy], &[(1, Combat), (2, Combat)]), None);
    let overrides = ("spawnflags", "64");
    assert_eq!(taken(&[guy, overrides], &[(1, Combat)]), Some(1));
    // An alert one is taken by name only.
    assert_eq!(taken(&[guy], &[(1, Alert)]), Some(1));
    let cop = ("m_iszEntity", "npc_metropolice");
    assert_eq!(taken(&[cop], &[(3, Alert)]), None);
    assert_eq!(taken(&[cop, overrides], &[(3, Alert)]), Some(3));
}

#[test]
fn who_is_free_goes_before_who_plays_another_script() {
    let world = world(&[("m_iszEntity", "guy")]);
    let mut scene = Scene::new(&world);
    scene.states[1].scripted_by = Some(3);
    assert_eq!(scene.find_script_actor(&world, 0), Some(2));
    scene.states[2].scripted_by = Some(3);
    assert_eq!(scene.find_script_actor(&world, 0), Some(1));
}

#[test]
fn a_cancelled_script_stops_looking_for_its_actor() {
    let mut world = world(&[
        ("m_iszEntity", "nobody"),
        ("OnCancelSequence", "tries,Add,1,0,-1"),
    ]);
    let tries = entity("math_counter", "tries", &[]);
    world.entities.push(tries);
    let mut scene = Scene::new(&world);
    scene.send(0, "BeginSequence", "");
    let run = |scene: &mut Scene, seconds: f64| {
        for _ in 0..(seconds / 0.1) as usize {
            scene.tick(&world, Vec3::ZERO, 0.1);
        }
    };
    run(&mut scene, 2.5);
    let before = scene.states[4].value;
    assert!(before >= 2., "{before}");
    scene.send(0, "CancelSequence", "");
    run(&mut scene, 3.);
    assert_eq!(scene.states[4].value, before);
}
