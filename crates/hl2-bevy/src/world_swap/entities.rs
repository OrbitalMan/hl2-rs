//! The entities an extension added to a map, before and after its content changed: which stay
//! as they are in play, which go and which come.
use modkit_core::{BrushModel, Entity, ModelInstance, World};
use std::collections::{BTreeSet, HashMap};

/// What the live map can make of an entity without a load, as `start_logic` and the host's
/// install make more of other classes (sounds, sprites, ropes, NPC templates).
const LIVE: &[&str] = &[
    "ai_goal_actbusy",
    "ai_goal_follow",
    "ai_goal_lead",
    "ambient_generic",
    "env_fog_controller",
    "env_lightglow",
    "env_smokestack",
    "env_spark",
    "env_sprite",
    "env_sun",
    "filter_activator_class",
    "filter_activator_name",
    "filter_multi",
    "func_breakable",
    "func_brush",
    "func_button",
    "func_door",
    "func_door_rotating",
    "func_illusionary",
    "func_useableladder",
    "info_ladder_dismount",
    "info_node_hint",
    "info_null",
    "keyframe_rope",
    "light",
    "light_dynamic",
    "light_spot",
    "logic_auto",
    "logic_branch",
    "logic_case",
    "logic_compare",
    "logic_relay",
    "logic_timer",
    "move_rope",
    "point_spotlight",
    "prop_door_rotating",
    "prop_dynamic",
    "prop_dynamic_override",
    "prop_physics",
    "prop_physics_multiplayer",
    "prop_physics_override",
    "scripted_sequence",
    "trigger_multiple",
];

/// An entity with the model only it has.
#[derive(Clone, Debug)]
pub(crate) struct Added {
    pub(crate) entity: Entity,
    /// Whether it is of the 3D skybox.
    pub(crate) background: bool,
    /// Its brush model, wound as a decoded map's.
    pub(crate) brush: Option<BrushModel>,
    pub(crate) instance: Option<ModelInstance>,
    pub(crate) ambient: Option<modkit_core::world_extension::ModelAmbient>,
}

impl Added {
    /// Everything that tells it from another but its baked light, which one that stays is given;
    /// a brush model counts by what it is, as its number depends on the models before it.
    fn content(&self) -> String {
        let own = self.entity.properties.iter();
        let own: Vec<_> = own
            .filter(|(k, v)| !(k.eq_ignore_ascii_case("model") && v.starts_with('*')))
            .collect();
        let brush = self.brush.as_ref().map(|b| (&b.surfaces, &b.brushes));
        format!("{own:?}{brush:?}{}", self.background)
    }
}

/// How the entities before and after line up, by their places in the two lists.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Lineup {
    /// For each entity after, the one before it continues.
    pub(crate) kept: Vec<Option<usize>>,
    pub(crate) gone: Vec<usize>,
}

/// Entities equal in everything continue, save the children of one that does not: they go with
/// their parent and come back on the new one. Those `lost` in play (places in `before`) come
/// back too, if the live map can make them.
pub(crate) fn line_up(before: &[Added], after: &[Added], lost: &[usize]) -> Lineup {
    let mut same = HashMap::<String, Vec<usize>>::new();
    for (i, entity) in before.iter().enumerate().rev() {
        same.entry(entity.content()).or_default().push(i);
    }
    let find = |e: &Added| same.get_mut(&e.content()).and_then(Vec::pop);
    let mut kept: Vec<Option<usize>> = after.iter().map(find).collect();
    for (entity, kept) in after.iter().zip(&mut kept) {
        // A logic_auto that removed itself has had its turn.
        let again = live_class(entity) && entity.entity.class() != "logic_auto";
        if again && kept.is_some_and(|i| lost.contains(&i)) {
            *kept = None;
        }
    }
    loop {
        let continued = |i: &usize| kept.contains(&Some(*i));
        let gone: Vec<usize> = (0..before.len()).filter(|i| !continued(i)).collect();
        let name = |e: &Added, key: &str| e.entity.get(key).map(str::to_ascii_lowercase);
        let new = after.iter().zip(&kept).filter(|(_, kept)| kept.is_none());
        let changed = new.map(|(e, _)| e).chain(gone.iter().map(|&i| &before[i]));
        let changed: Vec<String> = changed.filter_map(|e| name(e, "targetname")).collect();
        let orphan = |e: &Added| name(e, "parentname").is_some_and(|p| changed.contains(&p));
        let more = after.iter().zip(&kept);
        let more = more.filter(|(e, kept)| kept.is_some() && orphan(e)).count();
        if more == 0 {
            return Lineup { kept, gone };
        }
        for (entity, kept) in after.iter().zip(&mut kept) {
            if orphan(entity) {
                *kept = None;
            }
        }
    }
}

/// A brush entity that the live map can make, or take off whole.
pub(super) fn live_brush_class(class: &str) -> bool {
    let class = class.to_ascii_lowercase();
    class.starts_with("func_") && LIVE.contains(&class.as_str())
}

/// Whether the map's own `entity` can go from the running map or, if it `comes`, come back.
pub(super) fn live_own(entity: &Entity, comes: bool) -> bool {
    let class = entity.class().to_ascii_lowercase();
    let npc = class.starts_with("npc_");
    npc && (!comes || hl2_simulation::ai::spawn::can_come_back(entity))
        || matches!(
            class.as_str(),
            "prop_dynamic" | "prop_dynamic_override" | "ambient_generic"
        )
        || live_brush_class(&class)
}

/// Whether the map's own entity has all that the running map needs to take it back.
pub(super) fn complete_own(own: &Added) -> bool {
    let entity = &own.entity;
    let class = entity.class();
    if live_goal_class(class) || class == "ambient_generic" || npc_kind(entity).is_some() {
        return true;
    }
    let model = entity.get("model").filter(|model| !model.is_empty());
    let model = own.brush.is_some() || model.is_some_and(|model| !model.starts_with('*'));
    model && live_class(own)
}

/// Gives the map's own citizens who come back the models a load of `map` with these entities
/// would: who is there decides whose head is free.
pub(super) fn dress_citizens(
    returning: &mut [(usize, Added)],
    map: &str,
    (own, added): (&[Entity], &[Added]),
) {
    let citizen = |e: &Entity| e.class().eq_ignore_ascii_case("npc_citizen");
    if !returning.iter().any(|(_, back)| citizen(&back.entity)) {
        return;
    }
    let added = added.iter().map(|added| &added.entity);
    let mut world = World {
        name: map.to_owned(),
        entities: own.iter().chain(added).cloned().collect(),
        ..Default::default()
    };
    hl2_simulation::citizens::select_models(&mut world, hl2_simulation::ai::spawn::POOL_KEY);
    for (id, back) in returning {
        if citizen(&back.entity) {
            back.entity = world.entities[*id].clone();
        }
    }
}

/// A goal that `follow_map_entities` starts and that lets go when its entity goes.
pub(super) fn live_goal_class(class: &str) -> bool {
    matches!(class, "ai_goal_follow" | "ai_goal_lead")
}

/// An NPC's class and the model its keys name: one that moves on the running map can be
/// copied for another of the same.
pub(crate) type NpcKind = (String, Option<String>);

pub(crate) fn npc_kind(entity: &Entity) -> Option<NpcKind> {
    let class = entity.class().to_ascii_lowercase();
    let default = || hl2_simulation::ai::spawn::default_model(&class);
    let model = entity.get("model").or_else(default);
    let model = model.map(str::to_ascii_lowercase);
    class.starts_with("npc_").then_some((class, model))
}

pub(super) fn live_class(entity: &Added) -> bool {
    let class = entity.entity.class().to_ascii_lowercase();
    LIVE.contains(&class.as_str()) || load_decal(&entity.entity)
}

/// A decal applied at map load: it lives in the faces alone, which a swap compares and makes
/// anew. One with a name waits for an input.
pub(super) fn load_decal(entity: &Entity) -> bool {
    entity.class().eq_ignore_ascii_case("infodecal")
        && entity.get("targetname").is_none_or(str::is_empty)
}

/// A lamp that no input can reach: its light is baked and it does nothing else.
pub(super) fn baked_lamp(entity: &Entity) -> bool {
    matches!(entity.class(), "light" | "light_spot")
        && entity.get("targetname").is_none_or(str::is_empty)
}

/// Why the live map cannot take one of the entities that come, if it cannot.
pub(crate) fn refused(
    after: &[Added],
    lineup: &Lineup,
    (npcs, waters): (&BTreeSet<NpcKind>, &super::waters::Gone),
) -> Option<String> {
    let new = after.iter().zip(&lineup.kept).filter(|(_, k)| k.is_none());
    let copied = |e: &Added| {
        let loads = |(class, model): NpcKind| {
            let default = hl2_simulation::ai::spawn::default_model(&class);
            default.is_some_and(|d| model.is_some_and(|m| m.eq_ignore_ascii_case(d)))
        };
        npc_kind(&e.entity).is_some_and(|kind| npcs.contains(&kind) || loads(kind))
    };
    let (other, _) = new
        .into_iter()
        .find(|(e, _)| !live_class(e) && !copied(e) && !super::waters::comes_back(e, waters))?;
    let class = other.entity.class().to_ascii_lowercase();
    Some(format!("it adds a {class}"))
}

#[cfg(test)]
mod tests {
    use super::{Added, BTreeSet, Lineup, NpcKind, line_up};
    use modkit_core::{Brush, BrushModel, Entity};

    fn refused(after: &[Added], lineup: &Lineup, npcs: &BTreeSet<NpcKind>) -> Option<String> {
        super::refused(after, lineup, (npcs, &Default::default()))
    }

    fn added(pairs: &[(&str, &str)], size: f32) -> Added {
        let own = pairs.iter().map(|&(k, v)| (k.into(), v.into()));
        let (mins, maxs) = (glam::Vec3::ZERO, glam::Vec3::splat(size));
        Added {
            background: false,
            entity: Entity {
                properties: own.collect(),
            },
            brush: (size > 0.).then(|| BrushModel {
                id: pairs.len(),
                surfaces: Vec::new(),
                brushes: vec![Brush::cuboid(mins, maxs, 1)],
                mins,
                maxs,
            }),
            instance: None,
            ambient: None,
        }
    }

    #[test]
    fn an_entity_with_other_light_stays() {
        let mut prop = added(&[("classname", "prop_dynamic")], 0.);
        prop.ambient = Some(modkit_core::world_extension::ModelAmbient {
            cube: [glam::Vec3::ONE; 6],
            ..Default::default()
        });
        let old = [prop.clone(), prop.clone()];
        prop.ambient.as_mut().unwrap().cube[4].x = 0.5;
        let result = line_up(&old, &[old[0].clone(), prop], &[]);
        assert_eq!(result.kept, [Some(0), Some(1)]);
        assert!(result.gone.is_empty());
    }

    /// What another version takes out leaves nothing to spawn in its place.
    #[test]
    fn an_added_entity_goes_as_an_info_null_and_comes_back() {
        let lamp = added(&[("classname", "prop_dynamic"), ("model", "a/off.mdl")], 0.);
        let none = added(&[("classname", "info_null")], 0.);
        for (before, after) in [([lamp.clone()], [none.clone()]), ([none], [lamp])] {
            let lineup = line_up(&before, &after, &[]);
            assert_eq!(
                (&lineup.kept[..], &lineup.gone[..]),
                (&[None][..], &[0][..])
            );
            assert_eq!(refused(&after, &lineup, &Default::default()), None);
        }
    }

    /// A door in a new place keeps its entity though its model has another number; a resized
    /// sash goes with its glass, which comes back on the new one.
    #[test]
    fn equal_entities_continue_and_children_follow_their_parent() {
        let door = |model| added(&[("classname", "func_door"), ("model", model)], 8.);
        let sash = |size| added(&[("classname", "func_door"), ("targetname", "Sash")], size);
        let glass = added(
            &[("classname", "func_breakable"), ("parentname", "sash")],
            2.,
        );
        let pane = added(
            &[("classname", "func_breakable"), ("parentname", "other")],
            2.,
        );
        let before = [door("*7"), sash(8.), glass.clone(), pane.clone()];
        let after = [pane, glass, sash(9.), door("*5"), door("*6")];
        let expected = Lineup {
            kept: vec![Some(3), None, None, Some(0), None],
            gone: vec![1, 2],
        };
        let lineup = line_up(&before, &after, &[]);
        assert_eq!(lineup, expected);
        assert_eq!(refused(&after, &lineup, &Default::default()), None);
        let keys = [("classname", "npc_citizen"), ("model", "models/a.mdl")];
        let npc = [added(&keys, 0.)];
        let none = Default::default();
        let why = refused(&npc, &line_up(&[], &npc, &[]), &none);
        assert_eq!(why.as_deref(), Some("it adds a npc_citizen"));
        assert_eq!(
            refused(&npc, &line_up(&npc, &npc, &[]), &none),
            None,
            "already there"
        );
        let moving = super::npc_kind(&npc[0].entity).into_iter().collect();
        assert_eq!(
            refused(&npc, &line_up(&[], &npc, &[]), &moving),
            None,
            "one like it moves"
        );
        let plain = [added(&[("classname", "npc_barney")], 0.)];
        assert_eq!(
            refused(&plain, &line_up(&[], &plain, &[]), &none),
            None,
            "its class can be loaded"
        );
        for class in [
            "logic_case",
            "logic_branch",
            "filter_activator_name",
            "trigger_multiple",
        ] {
            let logic = [added(&[("classname", class)], 0.)];
            let lineup = line_up(&[], &logic, &[]);
            assert_eq!(refused(&logic, &lineup, &none), None, "{class}");
        }
        let decal = [added(&[("classname", "infodecal")], 0.)];
        let lineup = line_up(&[], &decal, &[]);
        assert_eq!(refused(&decal, &lineup, &none), None, "a face");
    }

    /// Glass broken in play comes back on its sash, which stays; a lost sash takes its glass
    /// along. What the live map cannot make stays lost rather than refusing the swap.
    #[test]
    fn what_was_lost_in_play_comes_back() {
        let sash = added(&[("classname", "func_door"), ("targetname", "sash")], 8.);
        let glass = [("classname", "func_breakable"), ("parentname", "sash")];
        let npc = added(&[("classname", "npc_citizen")], 0.);
        let all = [sash, added(&glass, 2.), npc];
        let lineup = |lost: &[usize]| line_up(&all, &all, lost);
        assert_eq!(lineup(&[1, 2]).kept, [Some(0), None, Some(2)]);
        assert_eq!(lineup(&[1, 2]).gone, [1]);
        assert_eq!(lineup(&[0]).kept, [None, None, Some(2)]);
        let auto = [added(&[("classname", "logic_auto")], 0.)];
        assert_eq!(line_up(&auto, &auto, &[0]).kept, [Some(0)], "fired already");
        let new = line_up(&[], &auto, &[]);
        assert_eq!(refused(&auto, &new, &Default::default()), None);
    }
}
