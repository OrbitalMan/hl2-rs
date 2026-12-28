//! Handles on moving leaves: where they are hung, which way up, and what a file may ask.

use crate::leaf_tests::{WALLS, built, hung, leaf, rooms};
use crate::{DESCRIPTORS, MapExtensions};
use glam::Vec3;
use modkit_core::World;
use modkit_core::world_extension::WorldExtension;

fn made(kits: &[&str], map: &str) -> World {
    let mut world = World::default();
    let extensions = MapExtensions::parse(kits, &[map]).unwrap().dark();
    extensions.extend("hl2", "m", &mut world, &crate::NO_MODELS);
    world
}

#[test]
fn only_handle_faces_change_and_they_are_lit_with_the_leaf() {
    let build = |extra: &str| {
        built(
            "wall_max_x",
            Vec3::X,
            &format!(r#"{{"opening":"door.hinged","x":104,"to":"b"{extra}}}"#),
        )
    };
    let paint = build("");
    let off = build(r#","handle":false"#);
    // Boxes of a file's own, as the frame of a glazed door.
    let mut kits = DESCRIPTORS.to_vec();
    kits.push(r#"{"id":"plate","kind":"fixture","parts":[{"min":[-1,-4,0],"max":[1,4,2],"material":"metal/a"}]}"#);
    let on = r#"[{"opening":"door.hinged","x":104,"to":"b","handle":"plate"}]"#;
    let on = made(&kits, &rooms("wall_max_x", Vec3::X, on));
    let (before, bare) = leaf(&off, "func_door_rotating");
    let (_, original) = leaf(&paint, "func_door_rotating");
    let (after, fitted) = leaf(&on, "func_door_rotating");
    assert_eq!(
        serde_json::to_value(original).unwrap(),
        serde_json::to_value(bare).unwrap()
    );
    assert_eq!(before.properties, after.properties);
    assert_eq!(bare.mins, fitted.mins);
    assert_eq!(bare.maxs, fitted.maxs);
    assert_eq!(
        serde_json::to_value(&bare.brushes).unwrap(),
        serde_json::to_value(&fitted.brushes).unwrap()
    );
    let extra = &fitted.surfaces[bare.surfaces.len()..];
    assert!(!extra.is_empty());
    assert!(extra.iter().all(|s| s.lightmap.is_some()));
}

#[test]
fn a_placement_overrides_only_the_handle_fields_it_names() {
    let mut kits = DESCRIPTORS.to_vec();
    kits.push(r#"{"id":"turn","use":"hinged","handle":{"at":22,"sides":"room","inset":4}}"#);
    kits.push(r#"{"id":"swing","kind":"opening","leaf":"turn","width":48,"height":108,"handle":{"angle":90}}"#);
    let map = rooms(
        "wall_max_x",
        Vec3::X,
        r#"[{"opening":"swing","x":104,"to":"b","handle":{"at":44}}]"#,
    );
    let mut world = World::default();
    MapExtensions::parse(&kits, &[&map]).unwrap().dark().extend(
        "hl2",
        "m",
        &mut world,
        &crate::NO_MODELS,
    );
    // On the room's side alone: right edge, four units in, 44 up. Clockwise from left is up.
    let [handle] = &hung(&world)[..] else {
        panic!("one handle")
    };
    let door = middle_of_leaf(&world);
    let off = handle.origin() - door;
    assert!(off.abs_diff_eq(Vec3::new(-2.5, -20., -10.), 1e-3), "{off}");
    let [out, hinge, _] = axes(handle);
    assert!(out.abs_diff_eq(-Vec3::X, 1e-3), "{out}");
    assert!(hinge.abs_diff_eq(Vec3::Z, 1e-3), "{hinge}");
}

/// The middle of the closed leaf that turns or slides.
fn middle_of_leaf(world: &World) -> Vec3 {
    let door = (world.entities.iter())
        .find(|e| e.class().starts_with("func_door"))
        .unwrap();
    let id = door.get("model").unwrap()[1..].parse::<usize>().unwrap();
    let model = world.brush_models.iter().find(|m| m.id == id).unwrap();
    door.origin() + (model.mins + model.maxs) / 2.
}

/// The way out of the leaf, to the hinges and up on a lever as it is hung.
fn axes(handle: &modkit_core::Entity) -> [Vec3; 3] {
    let angles = modkit_core::parse_vec3(handle.get("angles").unwrap()).unwrap();
    let [x, y, z] = angles.to_array().map(f32::to_radians);
    let turn = glam::Mat3::from_rotation_z(y)
        * glam::Mat3::from_rotation_y(x)
        * glam::Mat3::from_rotation_x(z);
    // On the door it is cut from the hinges are to -x and out is +y, or -y once mirrored.
    let mirrored = handle.get(crate::model_part::KEY).unwrap().ends_with(" 1");
    let out = if mirrored { -Vec3::Y } else { Vec3::Y };
    [out, -Vec3::X, Vec3::Z].map(|v| turn * v)
}

#[test]
fn a_lever_stands_upright_and_points_to_the_hinges_on_both_faces() {
    for (wall, front, left) in WALLS {
        for (hinge, side) in [("left", 1.), ("right", -1.)] {
            let opening = format!(
                r#"[{{"opening":"bare","x":104,"width":48,"height":108,"to":"b","hinge":"{hinge}"}}]"#
            );
            let mut kits = DESCRIPTORS.to_vec();
            kits.push(r#"{"id":"bare","use":"hinged"}"#);
            let world = made(&kits, &rooms(wall, front, &opening));
            let handles = hung(&world);
            assert_eq!(handles.len(), 2, "{wall} {hinge}");
            let to_hinge = left * side;
            let door_name = leaf(&world, "func_door_rotating").0.get("targetname");
            let door = middle_of_leaf(&world);
            for (handle, face) in handles.iter().zip([-front, front]) {
                let [out, along, up] = axes(handle);
                assert!(out.abs_diff_eq(face, 1e-3), "{wall} {hinge}: {out}");
                assert!(along.abs_diff_eq(to_hinge, 1e-3), "{wall} {hinge}: {along}");
                assert!(up.abs_diff_eq(Vec3::Z, 1e-3), "{wall} {hinge}: {up}");
                let off = handle.origin() - door;
                let wanted = face * 2.5 - to_hinge * (24. - 4.2) - Vec3::Z * 10.;
                assert!(off.abs_diff_eq(wanted, 1e-3), "{wall} {hinge}: {off}");
                assert_eq!(handle.get("parentname"), door_name);
            }
        }
    }
}

#[test]
fn a_bar_is_made_to_fit_and_a_double_door_keeps_its_handles_apart() {
    let bar = |width: u32| {
        let opening = format!(
            r#"{{"opening":"door.hinged","x":80,"width":{width},"to":"b","handle":"handle.push_bar"}}"#
        );
        let world = built("wall_max_x", Vec3::X, &opening);
        let scale = hung(&world)[0].get("modelscale").map(str::to_owned);
        scale.map_or(1., |s| s.parse::<f32>().unwrap())
    };
    assert_eq!(bar(48), 1.);
    assert!((bar(30) - (30. - 2.95 * 30. / 48.) / 42.3).abs() < 1e-3);
    let mut kits = DESCRIPTORS.to_vec();
    kits.push(r#"{"id":"twin","use":"hinged","paired":true}"#);
    let map = r#"[{"opening":"twin","x":80,"width":64,"height":108,"to":"b"}]"#;
    let world = made(&kits, &rooms("wall_max_x", Vec3::X, map));
    let doors = world.entities.iter();
    let doors: Vec<_> = doors
        .filter(|e| e.class() == "func_door_rotating")
        .collect();
    let handles = hung(&world);
    assert_eq!((doors.len(), handles.len()), (2, 4));
    for (n, handle) in handles.iter().enumerate() {
        assert_eq!(handle.get("parentnearest"), Some("1"));
        let far = |d: &modkit_core::Entity| d.origin().distance(handle.origin());
        assert!(far(doors[n / 2]) < far(doors[1 - n / 2]));
    }
}

/// The parts of the built-in handles are in the installed models, with what stands for them whole.
#[test]
#[ignore = "needs the owned installation"]
fn owned_handles_are_cut_out_of_the_installed_models() {
    let vfs = crate::station_tests::installed_files();
    // Which triangles the models have in them, counted on the installed files.
    for (name, triangles) in [
        ("lever", 126),
        ("window", 126),
        ("pull", 108),
        ("push_bar", 90),
        ("knob", 18),
    ] {
        let opening =
            format!(r#"{{"opening":"door.hinged","x":104,"to":"b","handle":"handle.{name}"}}"#);
        let mut world = built("wall_max_x", Vec3::X, &opening);
        let report = source_assets::models::append_models(&mut world, vfs);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        crate::model_part::grant(&mut world);
        assert!(world.warnings.is_empty(), "{:?}", world.warnings);
        let part = |i: &&modkit_core::ModelInstance| {
            let own = i.entity.map(|id| &world.entities[id]);
            own.is_some_and(|e| e.get(crate::model_part::KEY).is_some())
        };
        assert_eq!(world.model_instances.iter().filter(part).count(), 2);
        for i in world.model_instances.iter().filter(part) {
            let drawn = &world.model_assets[&i.asset_key()];
            let count: usize = drawn.iter().map(|s| s.indices.len() / 3).sum();
            assert_eq!(count, triangles, "{name}");
            // The bar's latch is at the free edge, where it meets the frame.
            let vertices = drawn.iter().flat_map(|s| &s.vertices);
            let tall = vertices.filter(|v| name == "push_bar" && v.position.z.abs() > 5.);
            assert!(tall.map(|v| v.position.x).all(|x| x > -8.));
        }
    }
}

#[test]
fn a_handle_needs_a_moving_leaf_and_model_hardware_has_no_placement() {
    for (id, choice, why) in [
        ("passage", "true", "moving leaf"),
        ("glass.window", "false", "moving leaf"),
        ("window.arched", "true", "moving leaf"),
        ("door.plain", r#"{"at":44}"#, "position"),
        ("door.plain", r#""handle.knob""#, "push_bar"),
        ("door.hinged", r#"{"at":113}"#, "at"),
        ("door.hinged", r#"{"inset":-1}"#, "inset"),
        ("door.hinged", r#"{"fixture":"armchair"}"#, "boxes"),
        ("door.hinged", r#"{"fixture":"bad"}"#, "unknown handle"),
        ("door.hinged", r#"{"angel":0}"#, "angel"),
    ] {
        let opening = format!(
            r#"[{{"opening":"{id}","width":48,"height":108,"x":104,"to":"b","handle":{choice}}}]"#
        );
        let map = rooms("wall_max_x", Vec3::X, &opening);
        let Err(e) = MapExtensions::parse(DESCRIPTORS, &[&map]) else {
            panic!("accepted {opening}")
        };
        assert!(e.contains(why), "{opening}: {e}");
    }
}

#[test]
#[ignore = "needs the owned installation"]
fn model_handle_selects_the_installed_body_on_every_leaf() {
    use source_assets::{install, models, vpk::Vfs};
    let vfs = Vfs::mount_game(&install::discover().unwrap(), "hl2").unwrap();
    for (id, count) in [("door.plain", 1), ("door.frosted", 2)] {
        for (value, expected) in [("false", 0), (r#""lever""#, 1), (r#""push_bar""#, 2)] {
            let opening = format!(r#"{{"opening":"{id}","x":96,"to":"b","handle":{value}}}"#);
            let world = built("wall_max_x", Vec3::X, &opening);
            let doors = world
                .entities
                .iter()
                .filter(|e| e.class() == "prop_door_rotating");
            assert_eq!(doors.clone().count(), count);
            for e in doors {
                let path = e.get("model").unwrap();
                assert_eq!(
                    models::entity_body(&vfs, e, 0, path),
                    expected,
                    "{id} {value}"
                );
            }
        }
    }
}

/// A handle has the light of the room on its side of the leaf, for as long as it is on it.
#[test]
fn a_handle_is_lit_from_its_own_side() {
    let map = rooms(
        "wall_max_x",
        Vec3::X,
        r#"[{"opening":"door.hinged","x":104,"to":"b","handle":true}]"#,
    );
    let mut world = World::default();
    let extensions = MapExtensions::parse(DESCRIPTORS, &[&map]).unwrap();
    extensions.extend("hl2", "m", &mut world, &crate::NO_MODELS);
    let light = |out: f32| {
        let own = |e: &modkit_core::Entity| {
            e.get(crate::model_part::KEY).is_some() && (e.origin().x - 260.) * out > 0.
        };
        let id = world.entities.iter().position(own).unwrap();
        let cube = world.model_ambient[&id].cube;
        cube.iter().map(|c| c.element_sum()).sum::<f32>()
    };
    // The lamp is in the first room.
    assert!(light(-1.) > 0.01, "{}", light(-1.));
    assert!(light(1.) < light(-1.) / 10.);
}
