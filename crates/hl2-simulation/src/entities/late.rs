//! Entities that come and go after the map loaded because the map's own content changed (an
//! editor's new version of it), as opposed to ones the game creates.
use super::Scene;
use modkit_core::{Entity, World};

impl Scene {
    /// Removes entity `id` and its children now, as their `Kill` input would on the next tick.
    pub fn remove_now(&mut self, id: usize) {
        if self.states.get(id).is_some_and(|s| !s.killed) {
            self.remove_entity(id);
        }
    }

    /// The entities removed so far, by the map, the player or the game.
    pub fn killed(&self) -> impl Iterator<Item = usize> + '_ {
        let killed = self.states.iter().enumerate().filter(|(_, s)| s.killed);
        killed.map(|(id, _)| id)
    }

    /// Both spawn poses say how a child sits on its parent, wherever the parent went since.
    fn seat_on_parent(&mut self, world: &World, id: usize, added: &[usize]) {
        let Some(parent) = self.states[id].parent.as_ref() else {
            return;
        };
        if parent.attachment.is_some() || added.contains(&parent.entity) {
            return;
        }
        let spawned = |id: usize| {
            let mut unreported = Default::default();
            Self::initial_state(world, &world.entities[id], &mut unreported)
        };
        let (child, parent) = (spawned(id), spawned(parent.entity));
        let (origin, rotation) = match super::movers::travels(world.entities[id].class()) {
            true => (child.base_origin, child.base_rotation),
            false => (child.origin, child.rotation),
        };
        let back = parent.rotation.inverse();
        if let Some(seat) = self.states[id].parent.as_mut() {
            seat.origin = back * (origin - parent.origin);
            seat.rotation = (back * rotation).normalize();
        }
        self.follow_parent(world, id);
    }

    /// Has the sun or fog of entity `id` take over what the map says of it now and did not
    /// `before`; what inputs made of the rest stays.
    pub fn follow_outdoors(&mut self, world: &World, id: usize, before: &Entity) {
        self.suns.follow(world, id, before);
        self.fog.follow(world, id, before);
    }

    /// Has the maker of entity `id` follow what the map says of it now and did not `before`.
    pub fn follow_maker(&mut self, world: &World, id: usize, before: &Entity) {
        // One that was taken out of the map has no state of its own yet.
        if before.class() == "info_null" {
            let mut unreported = Default::default();
            self.states[id] = Self::initial_state(world, &world.entities[id], &mut unreported);
        }
        self.makers.follow(world, id, before, self.time);
    }

    /// CAI_GoalEntity::Activate of a StartActive follow, lead or actbusy goal that came after
    /// the start, which the AI's own pass over the map's goals has been past.
    fn activate_late_goal(&mut self, world: &World, id: usize) {
        let goal = &world.entities[id];
        let starts = goal.get("StartActive").is_some_and(|v| v.trim() == "1");
        let class = goal.class();
        if starts && matches!(class, "ai_goal_follow" | "ai_goal_lead" | "ai_goal_actbusy") {
            self.ai_inputs
                .push((id, "activate".into(), String::new(), usize::MAX));
        }
    }

    /// What the map's start does once for its logic, for one that comes to the running map.
    /// A logic_auto fires OnMapSpawn then: OnNewGame is for a new game, and until the map's
    /// own think it goes with the others.
    fn start_late_logic(&mut self, world: &World, id: usize) {
        let entity = &world.entities[id];
        match entity.class() {
            "logic_auto" if !self.logic_autos_pending() => {
                self.fire(id, "OnMapSpawn", usize::MAX);
            }
            "logic_timer" => self.states[id].timer_at = self.time + self.timer_interval(entity),
            "scripted_sequence" => self.start_script_on_spawn(world, id),
            _ => {}
        }
    }

    /// Gives an actor that came back to the script that had the one of its name who went: it
    /// takes its pose from there, and the map may begin that script only once.
    fn resume_script(&mut self, world: &World, id: usize) {
        let name = |id: usize| {
            let actor = Some(&world.entities[id]).filter(|e| e.is_actor());
            actor.and_then(|e| e.get("targetname").filter(|name| !name.is_empty()))
        };
        let Some(own) = name(id) else { return };
        let same = |&i: &usize| {
            self.states[i].killed && name(i).is_some_and(|n| n.eq_ignore_ascii_case(own))
        };
        let Some(before) = (0..id).rev().find(same) else {
            return;
        };
        let before = &mut self.states[before];
        let posed = before.script_post_idle.take();
        let Some(script) = before.scripted_by.take().or(posed) else {
            return;
        };
        let script_state = &mut self.states[script];
        if script_state.killed || world.entities[script].class() != "scripted_sequence" {
            return;
        }
        script_state.script_actor = None;
        script_state.script_move = None;
        script_state.script_finish = None;
        script_state.post_idle_done = None;
        let input = match script_state.script_wait {
            true => "MoveToPosition",
            false => "BeginSequence",
        };
        self.queue_script_input(script, input, 0.);
    }

    /// After `removed` entities went and `added` ones were spawned (`spawn_entity`), gives the
    /// new ones what the map's start gives its own: parents, lights and ladders. A
    /// child of a parent that stayed takes its place on it as it stands now (an open window).
    pub fn follow_map_entities(&mut self, world: &World, removed: &[usize], added: &[usize]) {
        for &id in removed {
            self.suns.remove(id);
            self.fog.remove(id);
            self.ambient.remove(id, &mut self.sounds);
            self.steam_jets.jets.remove(&id);
        }
        for &id in added {
            self.suns.spawn_one(world, id);
            self.fog.spawn_one(world, id);
            self.sprites.spawn_at(world, id);
            self.lightglows.spawn_at(world, id);
            self.env_sparks.spawn_at(world, id, self.time);
            self.spotlights.spawn_at(world, id);
            self.steam_jets.spawn_at(world, id);
            self.ambient
                .spawn_at(world, id, self.time, &mut self.sounds);
            self.setup_parent_for(world, id);
            self.seat_on_parent(world, id, added);
            self.dynamic_lights.spawn_one(world, id, self.time);
            self.activate_late_goal(world, id);
            self.start_late_logic(world, id);
            self.resume_script(world, id);
        }
        let water = |id: &usize| world.entities[*id].class() == "func_water_analog";
        if added.iter().any(water) {
            self.trains.find_moving_water(world);
        }
        super::inputs::follow_lights(self, world, (removed, added));
        self.spotlights.retrace();
        let ladder = |id: &usize| {
            matches!(
                world.entities[*id].class(),
                "func_useableladder" | "func_ladderendpoint" | "info_ladder_dismount"
            )
        };
        if removed.iter().chain(added).any(ladder) {
            let states = &self.states;
            let live = |id: usize| !states[id].killed;
            self.trains.player_ladders.respawn(&world.entities, live);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Scene, World};
    use glam::{Quat, Vec3};
    use modkit_core::Entity;

    fn entity(pairs: &[(&str, &str)]) -> Entity {
        let own = pairs.iter().map(|&(k, v)| (k.into(), v.into()));
        Entity {
            properties: own.collect(),
        }
    }

    /// New glass on a window that stands open sits in its sash, not where the closed one was.
    #[test]
    fn a_child_spawned_late_sits_on_its_parent_as_it_stands() {
        let sash = entity(&[
            ("classname", "func_door_rotating"),
            ("targetname", "sash"),
            ("origin", "100 0 0"),
        ]);
        let glass = entity(&[
            ("classname", "func_breakable"),
            ("parentname", "sash"),
            ("origin", "110 0 0"),
        ]);
        let mut world = World {
            entities: vec![sash, glass.clone()],
            ..Default::default()
        };
        let mut scene = Scene::new(&world);
        let turned = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        scene.states[0].rotation = turned;
        scene.remove_now(1);
        assert_eq!(scene.killed().collect::<Vec<_>>(), [1]);
        let new = scene.spawn_entity(&mut world, glass);
        scene.follow_map_entities(&world, &[1], &[new]);
        let state = &scene.states[new];
        let at = Vec3::new(100., 10., 0.);
        assert!(state.origin.distance(at) < 1e-3, "{}", state.origin);
        assert!(state.rotation.angle_between(turned) < 1e-3);
    }

    /// A door replaced by one of the same name: its glass goes with it, the new glass rides
    /// the new door, and lights and ladders follow the entities that are there now.
    #[test]
    fn replaced_entities_get_what_the_maps_start_gives() {
        let sash = entity(&[("classname", "func_door_rotating"), ("targetname", "sash")]);
        let glass = entity(&[("classname", "func_breakable"), ("parentname", "sash")]);
        let ladder = |x: &str| {
            entity(&[
                ("classname", "func_useableladder"),
                ("point0", &format!("{x} 0 128")),
                ("point1", &format!("{x} 0 0")),
            ])
        };
        let mut world = World {
            entities: vec![sash.clone(), glass.clone(), ladder("0"), ladder("64")],
            ..Default::default()
        };
        let mut scene = Scene::new(&world);
        assert!(scene.trains.player_ladders.input(3, "disable"));
        for id in [0, 2] {
            scene.remove_now(id);
        }
        assert!(scene.states[1].killed, "the child goes with its parent");
        let light = entity(&[("classname", "light_dynamic"), ("brightness", "1")]);
        let added = [glass, sash, light, ladder("128")];
        let added = added.map(|e| scene.spawn_entity(&mut world, e));
        scene.follow_map_entities(&world, &[0, 1, 2], &added);
        let parent = scene.states[added[0]].parent.as_ref().unwrap();
        assert_eq!(parent.entity, added[1], "not the door that went");
        assert!(scene.dynamic_lights.input(added[2], "turnoff"));
        let ladders = &mut scene.trains.player_ladders;
        assert_eq!(ladders.lines(), [(3, false), (added[3], true)]);
    }

    /// A relay and the lights of one style: a light that joins others is as they are, and one
    /// alone starts as its map says.
    #[test]
    fn a_light_that_comes_late_is_switched_with_its_style() {
        use modkit_core::StyledLightmap;
        let light = |style: &str, flags: &str| {
            entity(&[
                ("classname", "light"),
                ("targetname", "lamp"),
                ("style", style),
                ("spawnflags", flags),
            ])
        };
        let lit = |styles: &[u16]| StyledLightmap {
            styles: styles.iter().map(|s| (*s, Vec::new())).collect(),
            ..Default::default()
        };
        let mut world = World {
            entities: vec![light("64", "0")],
            lightmap_styles: vec![lit(&[64])],
            ..Default::default()
        };
        let mut scene = Scene::new(&world);
        scene.lightstyles.switch(0, Some(false));
        let relay = entity(&[
            ("classname", "logic_relay"),
            ("targetname", "all_on"),
            ("OnTrigger", "lamp,TurnOn,,0,-1"),
        ]);
        world.lightmap_styles = vec![lit(&[64, 65])];
        let added = [light("64", "0"), light("65", "0"), light("66", "1"), relay];
        let added = added.map(|e| scene.spawn_entity(&mut world, e));
        scene.remove_now(0);
        scene.follow_map_entities(&world, &[0], &added[1..]);
        assert!(scene.lightstyles.join(99, 65) && !scene.lightstyles.join(99, 64));
        let values = |scene: &Scene| [64, 65, 66].map(|s| scene.lightstyles.value(s));
        assert_eq!(values(&scene), [0., 1., 0.]);
        scene.follow_map_entities(&world, &[], &added[..1]);
        assert_eq!(values(&scene), [1., 1., 0.], "alone on its style now");
        scene.lightstyles.switch(added[0], Some(false));
        let more = scene.spawn_entity(&mut world, light("64", "0"));
        scene.follow_map_entities(&world, &[], &[more]);
        assert_eq!(values(&scene), [0., 1., 0.], "as the other one");
        let next = scene.spawn_entity(&mut world, light("64", "0"));
        scene.follow_map_entities(&world, &[added[0], more], &[next]);
        assert_eq!(values(&scene), [0., 1., 0.], "as those it replaces");
        let generation = scene.lightstyles.generation();
        scene.send_named("all_on", "Trigger", "", 0.);
        for _ in 0..3 {
            scene.tick(&world, Vec3::ZERO, 0.015);
        }
        assert_eq!(values(&scene), [1.; 3]);
        assert!(scene.lightstyles.generation() > generation);
        // Not in the queue, which waits while play is paused.
        scene.send_named("lamp", "TurnOn", "", 0.);
        scene.deliver_now(&world, next, "TurnOff", "");
        assert_eq!(values(&scene), [0., 1., 1.]);
    }

    #[test]
    fn a_logic_auto_added_to_a_running_map_fires_on_map_spawn_alone() {
        use crate::entities::IoTrace;
        use modkit_core::{Entity, World};
        let mut world = World::default();
        let mut scene = Scene::new(&world);
        scene.io_trace = Some(IoTrace::default());
        let keys = [
            ("classname", "logic_auto"),
            ("OnMapSpawn", "relay,Trigger,,0,-1"),
            ("OnNewGame", "relay,Enable,,0,-1"),
        ];
        let auto = Entity {
            properties: keys.map(|(k, v)| (k.to_owned(), v.to_owned())).to_vec(),
        };
        // Past the think of the map's own.
        scene.think_logic_autos_now(&world);
        let id = scene.spawn_entity(&mut world, auto);
        scene.follow_map_entities(&world, &[], &[id]);
        let lines = scene.io_trace.as_mut().unwrap().take_lines(&world);
        assert_eq!(lines, ["(0.00) output: (logic_auto,) -> (relay,Trigger)()"]);
    }

    /// Music and smoke that come to the running map start as its own do, and go silent with it.
    /// A trigger that comes to the running map tells of who is in it already, and one that
    /// goes tells of nobody.
    #[test]
    fn a_trigger_added_to_a_running_map_works_until_it_goes() {
        let half = Vec3::splat(64.);
        let mut world = World {
            brush_models: vec![modkit_core::BrushModel {
                id: 1,
                surfaces: Vec::new(),
                brushes: vec![modkit_core::Brush::cuboid(-half, half, 2)],
                mins: -half,
                maxs: half,
            }],
            entities: vec![entity(&[
                ("classname", "logic_relay"),
                ("targetname", "in"),
            ])],
            ..Default::default()
        };
        let mut scene = Scene::new(&world);
        let touched = |scene: &mut Scene, world: &World, feet: Vec3, id: usize| {
            for _ in 0..3 {
                scene.tick(world, feet, 0.015);
            }
            scene.player_touches(id)
        };
        scene.tick(&world, Vec3::ZERO, 0.015);
        let trigger = entity(&[
            ("classname", "trigger_multiple"),
            ("model", "*1"),
            ("spawnflags", "1"),
            ("OnStartTouch", "in,Kill,,0,-1"),
        ]);
        let id = scene.spawn_entity(&mut world, trigger);
        scene.follow_map_entities(&world, &[], &[id]);
        assert!(touched(&mut scene, &world, Vec3::ZERO, id));
        assert!(scene.states[0].killed, "its output ran");
        assert!(!touched(&mut scene, &world, Vec3::X * 500., id));
        scene.remove_now(id);
        scene.follow_map_entities(&world, &[id], &[]);
        assert!(!touched(&mut scene, &world, Vec3::ZERO, id));
    }

    #[test]
    fn sounds_and_smoke_come_and_go_with_their_entities() {
        use crate::sounds::AmbientControl;
        let mut world = World::default();
        let mut scene = Scene::new(&world);
        let sound = |flags: &str| {
            let class = ("classname", "ambient_generic");
            entity(&[
                class,
                ("message", "a.wav"),
                ("health", "10"),
                ("spawnflags", flags),
            ])
        };
        let smoke = entity(&[("classname", "env_smokestack"), ("InitialState", "1")]);
        let added = [sound("0"), sound("16"), smoke];
        let added = added.map(|e| scene.spawn_entity(&mut world, e));
        scene.follow_map_entities(&world, &[], &added);
        let heard = |scene: &mut Scene| {
            let sounds = std::mem::take(&mut scene.sounds);
            sounds
                .iter()
                .filter_map(|s| s.ambient)
                .collect::<Vec<AmbientControl>>()
        };
        let started = heard(&mut scene);
        assert!(
            matches!(started[..], [AmbientControl::Play { id, .. }] if id == added[0]),
            "{started:?}"
        );
        assert!(scene.steam_jets.jets[&added[2]].emit);
        scene.remove_now(added[0]);
        scene.follow_map_entities(&world, &added, &[]);
        assert!(heard(&mut scene).contains(&AmbientControl::Stop(added[0])));
        assert!(scene.steam_jets.jets.is_empty());
    }

    /// A timer counts its interval from when it comes, not from the map's start.
    #[test]
    fn a_timer_added_to_a_running_map_waits_its_interval() {
        let mut world = World::default();
        let mut scene = Scene::new(&world);
        scene.tick(&world, Vec3::ZERO, 5.);
        let timer = entity(&[("classname", "logic_timer"), ("RefireTime", "2")]);
        let id = scene.spawn_entity(&mut world, timer);
        scene.follow_map_entities(&world, &[], &[id]);
        assert!((scene.states[id].timer_at - scene.time - 2.).abs() < 1e-6);
    }
}
