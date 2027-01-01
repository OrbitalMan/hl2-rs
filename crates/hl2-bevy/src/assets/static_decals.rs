//! Static map decals (infodecal) applied at map load.
use super::{asset_path, definition, scalar};
use anyhow::{Context, Result, bail};
use modkit_core::World;
use modkit_core::decals::{FaceRuns, static_decal_near};
use source_assets::vpk::Vfs;
use std::collections::BTreeMap;

/// CDecal::StaticDecal: infodecals without a targetname are applied at map load (named ones
/// wait for an input and are not handled yet). Size is the decal's base texture in world
/// units times `$decalscale`.
pub(super) fn add_static_decals(
    world: &mut World,
    vfs: &Vfs,
    errors: &mut Vec<String>,
) -> Vec<(modkit_core::Surface, super::DecalLayer)> {
    let decals: Vec<_> = world
        .entities
        .iter()
        .filter(|e| e.class() == "infodecal" && e.get("targetname").is_none_or(str::is_empty))
        .filter_map(|e| {
            Some((
                e.origin(),
                e.get("texture")?.replace('\\', "/").to_lowercase(),
            ))
        })
        .collect();
    // Decals go on brush models meanwhile; the map's own faces stay as they are.
    let runs = FaceRuns::of(&world.surfaces);
    let bodies = bodies(world);
    let mut specs = BTreeMap::new();
    let mut ordinary = Vec::new();
    let mut added = Vec::new();
    for (placement, (origin, material)) in decals.into_iter().enumerate() {
        let size =
            *specs
                .entry(material.clone())
                .or_insert_with(|| match decal_spec(vfs, &material) {
                    Ok(size) => Some(size),
                    Err(e) => {
                        errors.push(format!("infodecal {material}: {e:#}"));
                        None
                    }
                });
        if let Some((size, sorted)) = size {
            let struck = struck_entity(world, &bodies, origin);
            if struck.is_some_and(|body| attach(world, body, origin, (size, &material))) {
                continue;
            }
            let pieces = static_decal_near((&world.surfaces, &runs), origin, size, &material);
            let on_entity = entity_decal_ext(
                world,
                &bodies,
                origin,
                (size, &material),
                !pieces.is_empty(),
            );
            if pieces.is_empty() && !on_entity {
                errors.push(format!(
                    "infodecal {material} at {origin}: no surface in reach"
                ));
            }
            if sorted {
                added.extend(pieces.into_iter().map(|piece| (placement, piece)));
            } else {
                ordinary.extend(pieces);
            }
        }
    }
    world.surfaces.extend(ordinary);
    super::decal_order::separate(added, &mut world.surfaces, &mut world.overlays)
}
fn decal_spec(vfs: &Vfs, material: &str) -> Result<(glam::Vec2, bool)> {
    let definition = definition(vfs, material, 0, true)?;
    let base = definition
        .properties
        .get("$basetexture")
        .context("decal has no $basetexture")?;
    let path = asset_path(base, ".vtf")?;
    let data = vfs
        .read(&path)?
        .with_context(|| format!("VTF absent: {path}"))?;
    if data.get(..4) != Some(b"VTF\0") || data.len() < 20 {
        bail!("not a VTF: {path}");
    }
    let width = f32::from(u16::from_le_bytes([data[16], data[17]]));
    let height = f32::from(u16::from_le_bytes([data[18], data[19]]));
    let scale = scalar(&definition.properties, "$decalscale", 1.)?;
    let sorted = super::metadata(&definition).is_ok_and(|m| {
        matches!(
            crate::rendering::alpha_mode(&m),
            bevy::prelude::AlphaMode::Blend
                | bevy::prelude::AlphaMode::Add
                | bevy::prelude::AlphaMode::Multiply
        )
    });
    Ok((glam::Vec2::new(width, height) * scale, sorted))
}

/// CDecal::StaticDecal's trace selects the receiving entity. Its faces are tested separately.
const TRACE_REACH: f32 = 5.;

/// A solid brush entity: its model by its index, and where it spawns.
struct Body {
    model: usize,
    origin: glam::Vec3,
    turn: glam::Quat,
}

impl Body {
    /// A point of the map in the frame its model has where it spawns (VectorITransform).
    fn local(&self, point: glam::Vec3) -> glam::Vec3 {
        self.turn * (point - self.origin)
    }

    /// A decal's place in that frame, if its model comes within `reach` of it.
    fn within(&self, world: &World, origin: glam::Vec3, reach: f32) -> Option<glam::Vec3> {
        let (model, local) = (&world.brush_models[self.model], self.local(origin));
        let reach = glam::Vec3::splat(reach);
        let near = local.cmpge(model.mins - reach).all() && local.cmple(model.maxs + reach).all();
        near.then_some(local)
    }
}

/// The solid brush entities, in their order.
fn bodies(world: &World) -> Vec<Body> {
    let places = world.brush_models.iter().enumerate();
    // The first of a number counts.
    let places: BTreeMap<usize, usize> = places.rev().map(|(i, m)| (m.id, i)).collect();
    let bodies = world.entities.iter().filter_map(|e| {
        let id = e.get("model")?.strip_prefix('*')?.parse::<usize>().ok()?;
        let model = *places.get(&id)?;
        let angles = modkit_core::parse_vec3(e.get("angles").unwrap_or("0 0 0"));
        let rotation = hl2_simulation::grab::source_angles(angles.unwrap_or_default().to_array());
        hl2_simulation::brush_solidity::solid(e).then(|| Body {
            model,
            origin: e.origin(),
            turn: rotation.inverse(),
        })
    });
    bodies.collect()
}

/// CDecal::StaticDecal gives a decal to what its MASK_SOLID line through the decal's place
/// hits first. The brush entity that line hits before the world, if it does: Breen's poster of
/// d1_trainstation_04 belongs to the secret door, though the wall around it is flush with it.
fn struck_entity<'a>(world: &World, bodies: &'a [Body], origin: glam::Vec3) -> Option<&'a Body> {
    let ends = [
        origin - glam::Vec3::splat(TRACE_REACH),
        origin + glam::Vec3::splat(TRACE_REACH),
    ];
    let hit = |brushes: &[modkit_core::Brush], [start, end]: [glam::Vec3; 2]| {
        let (point, solid) = (glam::Vec3::ZERO, hl2_simulation::npc_probe::SOLID_MASK);
        let trace = modkit_core::trace_brushes(brushes, start, end, point, point, solid);
        if trace.start_solid {
            0.
        } else {
            trace.fraction
        }
    };
    let (body, at) = bodies
        .iter()
        .filter_map(|body| {
            body.within(world, origin, TRACE_REACH)?;
            let line = ends.map(|end| body.local(end));
            Some((body, hit(&world.brush_models[body.model].brushes, line)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    (at < 1. && at < hit(&world.brushes, ends)).then_some(body)
}

/// Puts a decal on the model of a solid brush entity, in the entity's spawn frame, so it moves
/// with it: d1_trainstation_01's car keeps its trash, stains and window cracks on the
/// func_tracktrain. False when no face of it is in reach.
fn attach(
    world: &mut World,
    body: &Body,
    origin: glam::Vec3,
    (size, material): (glam::Vec2, &str),
) -> bool {
    let Some(local) = body.within(world, origin, TRACE_REACH) else {
        return false;
    };
    let surfaces = &mut world.brush_models[body.model].surfaces;
    let pieces = modkit_core::decals::entity_static_decal(surfaces, local, size, material);
    let any = !pieces.is_empty();
    surfaces.extend(pieces);
    any
}

/// Where neither the line nor a world face takes a decal: solid brush entities within the
/// decal's span (d1_trainstation_01's car, or a wide decal spanning built glass panes).
#[cfg(test)]
fn entity_decal(world: &mut World, origin: glam::Vec3, size: glam::Vec2, material: &str) -> bool {
    let bodies = bodies(world);
    entity_decal_ext(world, &bodies, origin, (size, material), false)
}

/// Projects onto solid brush entities within the decal's span. When `unlightmapped_only` is true
/// (a world face already took the decal), only ambient-lit faces without a lightmap (built glass
/// panes) receive spanning pieces so world decals never bleed onto flush lightmapped doors.
fn entity_decal_ext(
    world: &mut World,
    bodies: &[Body],
    origin: glam::Vec3,
    (size, material): (glam::Vec2, &str),
    unlightmapped_only: bool,
) -> bool {
    let span = size.max_element() * 0.5 + TRACE_REACH;
    let hits: Vec<_> = bodies
        .iter()
        .filter_map(|body| {
            let (index, local) = (body.model, body.within(world, origin, span)?);
            let surfaces = &world.brush_models[index].surfaces;
            let pieces = if unlightmapped_only {
                let glass: Vec<_> = surfaces
                    .iter()
                    .filter(|s| s.lightmap.is_none())
                    .cloned()
                    .collect();
                modkit_core::decals::entity_static_decal(&glass, local, size, material)
            } else {
                modkit_core::decals::entity_static_decal(surfaces, local, size, material)
            };
            (!pieces.is_empty()).then_some((index, pieces))
        })
        .collect();
    if hits.is_empty() {
        return false;
    }
    for (index, pieces) in hits {
        world.brush_models[index].surfaces.extend(pieces);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::decal_order::separate;
    use modkit_core::{BrushModel, Entity, Surface, Vertex};

    fn wall() -> Surface {
        // A wall in the model's XZ plane facing -Y, in the brush model's own frame.
        let corner = |x: f32, z: f32| Vertex {
            normal: Default::default(),
            position: glam::Vec3::new(x, 0., z),
            uv: glam::Vec2::new(x / 100., -z / 100.),
            color: [255; 4],
            light_uv: glam::Vec2::new(x / 100., z / 100.),
            skin: None,
        };
        Surface {
            flex_source: None,
            background: false,
            material: "wall".into(),
            lightmap: Some(0),
            vertices: vec![
                corner(0., 0.),
                corner(100., 100.),
                corner(100., 0.),
                corner(0., 100.),
            ],
            indices: vec![0, 1, 2, 0, 3, 1],
        }
    }

    #[test]
    fn decal_groups_connect_overlaps_and_leave_isolated_pieces_batched() {
        let receiver = [wall()];
        let projected = |x: f32| {
            modkit_core::decals::static_decal(
                &receiver,
                glam::Vec3::new(x, 0., 50.),
                glam::Vec2::splat(20.),
                "paint",
            )
            .pop()
            .unwrap()
        };
        let pieces = [10., 25., 40., 80.]
            .into_iter()
            .enumerate()
            .map(|(id, x)| (id, projected(x)))
            .collect();
        let mut ordinary = Vec::new();
        let layered = separate(pieces, &mut ordinary, &mut Vec::new());
        assert_eq!(ordinary.len(), 1);
        let layers: Vec<_> = layered.iter().map(|(_, layer)| layer.order).collect();
        assert_eq!(layers, [0, 1, 2]);
        for (_, layer) in &layered[1..] {
            assert_eq!(layer.bounds, layered[0].1.bounds);
        }
    }

    fn patch(material: &str, x: f32, page: usize) -> Surface {
        let mut surface = wall();
        surface.material = material.into();
        surface.lightmap = Some(page);
        for vertex in &mut surface.vertices {
            vertex.position.x += x;
            vertex.normal = glam::Vec3::Y;
        }
        surface
    }

    #[test]
    fn an_earlier_use_on_the_same_page_sets_the_order_on_another_wall() {
        for (page, expected) in [(0, ["z", "a"]), (1, ["a", "z"])] {
            let pieces = vec![
                (0, patch("z", 200., page)),
                (1, patch("a", 0., 0)),
                (2, patch("z", 10., 0)),
            ];
            let mut ordinary = Vec::new();
            let layered = separate(pieces, &mut ordinary, &mut Vec::new());
            assert_eq!(ordinary.len(), 1);
            let order: Vec<_> = layered
                .iter()
                .map(|(surface, layer)| (surface.material.as_str(), layer.order))
                .collect();
            assert_eq!(order, [(expected[0], 0), (expected[1], 1)]);
        }
    }

    #[test]
    fn a_repeated_material_draws_earlier_within_its_original_group() {
        let pieces = vec![
            (0, patch("paper", 0., 0)),
            (1, patch("ink", 10., 0)),
            (2, patch("paper", 20., 0)),
        ];
        let layered = separate(pieces, &mut Vec::new(), &mut Vec::new());
        let positions: Vec<_> = layered
            .iter()
            .map(|(surface, _)| surface.vertices[0].position.x)
            .collect();
        assert_eq!(positions, [20., 0., 10.]);
    }

    #[test]
    fn a_poster_draws_above_the_overlay_it_touches() {
        let mut overlays = vec![patch("ivy", 0., 0), patch("far", 200., 0)];
        let pieces = vec![(0, patch("poster", 50., 0))];
        let mut ordinary = Vec::new();
        let layered = separate(pieces, &mut ordinary, &mut overlays);
        assert!(ordinary.is_empty());
        assert_eq!(overlays.len(), 1);
        assert_eq!(overlays[0].material, "far");
        assert_eq!(layered.len(), 2);
        assert_eq!(layered[0].0.material, "ivy");
        assert_eq!(layered[1].0.material, "poster");
        assert_eq!(layered[0].1.bounds, layered[1].1.bounds);
        assert!(layered[0].1.order < layered[1].1.order);
    }

    fn entity(pairs: &[(&str, &str)]) -> Entity {
        Entity {
            properties: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    /// d1_trainstation_01's car: an infodecal with no world face in reach lands on the solid
    /// brush entity it touches, in that entity's frame; a trigger's model is never decaled.
    #[test]
    fn a_decal_out_of_the_worlds_reach_attaches_to_a_solid_brush_entity() {
        let model = |id| BrushModel {
            id,
            surfaces: vec![wall()],
            brushes: Vec::new(),
            mins: glam::Vec3::ZERO,
            maxs: glam::Vec3::new(100., 0., 100.),
        };
        let mut world = World {
            brush_models: vec![model(1), model(2)],
            ..Default::default()
        };
        world.entities.push(entity(&[
            ("classname", "trigger_once"),
            ("model", "*2"),
            ("origin", "1000 0 0"),
        ]));
        world.entities.push(entity(&[
            ("classname", "func_tracktrain"),
            ("model", "*1"),
            ("origin", "1000 0 0"),
        ]));
        let size = glam::Vec2::new(20., 10.);
        assert!(entity_decal(
            &mut world,
            glam::Vec3::new(1050., 2., 50.),
            size,
            "trash"
        ));
        let train = &world.brush_models[0].surfaces;
        assert_eq!(train.len(), 2);
        assert_eq!(train[1].material, "trash");
        // In the model's frame: around local x 50, not world x 1050.
        assert!(
            train[1]
                .vertices
                .iter()
                .all(|v| (v.position.x - 50.).abs() <= 10.01)
        );
        assert_eq!(world.brush_models[1].surfaces.len(), 1);
        // Out of every model's reach: nothing.
        assert!(!entity_decal(
            &mut world,
            glam::Vec3::new(1050., 30., 50.),
            size,
            "trash"
        ));
    }

    /// A wide infodecal centred between two unlightmapped glass panes reaches both brush entities.
    #[test]
    fn a_wide_decal_reaches_multiple_unlightmapped_brush_entities() {
        let mut pane = wall();
        pane.lightmap = None;
        let model = |id| BrushModel {
            id,
            surfaces: vec![pane.clone()],
            brushes: Vec::new(),
            mins: glam::Vec3::ZERO,
            maxs: glam::Vec3::new(100., 0., 100.),
        };
        let mut world = World {
            brush_models: vec![model(1), model(2)],
            ..Default::default()
        };
        world.entities.push(entity(&[
            ("classname", "func_breakable"),
            ("model", "*1"),
            ("origin", "0 0 0"),
        ]));
        world.entities.push(entity(&[
            ("classname", "func_breakable"),
            ("model", "*2"),
            ("origin", "120 0 0"),
        ]));
        assert!(entity_decal(
            &mut world,
            glam::Vec3::new(110., 2., 50.),
            glam::Vec2::splat(256.),
            "decals/ivy03"
        ));
        for model in &world.brush_models {
            assert_eq!(model.surfaces.len(), 2);
            assert_eq!(model.surfaces[1].material, "decals/ivy03");
            assert_eq!(model.surfaces[1].lightmap, None);
        }
    }

    /// A world-wall decal spans onto adjacent unlightmapped built glass panes, while never
    /// bleeding onto an adjacent lightmapped flush door.
    #[test]
    fn a_wall_decal_spans_onto_unlightmapped_glass_but_not_a_flush_door() {
        let mut pane = wall();
        pane.lightmap = None;
        let mut world = World {
            surfaces: vec![wall()],
            brush_models: vec![
                BrushModel {
                    id: 1,
                    surfaces: vec![pane],
                    brushes: Vec::new(),
                    mins: glam::Vec3::ZERO,
                    maxs: glam::Vec3::new(100., 0., 100.),
                },
                BrushModel {
                    id: 2,
                    surfaces: vec![wall()],
                    brushes: Vec::new(),
                    mins: glam::Vec3::ZERO,
                    maxs: glam::Vec3::new(100., 0., 100.),
                },
            ],
            ..Default::default()
        };
        world.entities.push(entity(&[
            ("classname", "func_breakable"),
            ("model", "*1"),
            ("origin", "100 0 0"),
        ]));
        world.entities.push(entity(&[
            ("classname", "func_door"),
            ("model", "*2"),
            ("origin", "-100 0 0"),
        ]));
        let bodies = bodies(&world);
        assert!(entity_decal_ext(
            &mut world,
            &bodies,
            glam::Vec3::new(50., 2., 50.),
            (glam::Vec2::splat(256.), "decals/ivy03"),
            true,
        ));
        assert_eq!(
            world.brush_models[0].surfaces.len(),
            2,
            "unlightmapped glass pane must receive spanning world decal"
        );
        assert_eq!(
            world.brush_models[1].surfaces.len(),
            1,
            "lightmapped flush door must not receive world-wall bleed"
        );
    }

    /// The secret door of d1_trainstation_04: the wall beside it lies in the same plane.
    #[test]
    fn a_decal_goes_to_the_door_its_line_hits_and_not_to_the_wall_flush_with_it() {
        let solid = |min, max| modkit_core::Brush::cuboid(min, max, 1);
        let mut world = World {
            surfaces: vec![wall()],
            brushes: vec![solid(
                glam::Vec3::new(0., 0., 0.),
                glam::Vec3::new(100., 8., 100.),
            )],
            brush_models: vec![BrushModel {
                id: 1,
                surfaces: vec![wall()],
                brushes: vec![solid(glam::Vec3::ZERO, glam::Vec3::new(100., 4., 100.))],
                mins: glam::Vec3::ZERO,
                maxs: glam::Vec3::new(100., 4., 100.),
            }],
            ..Default::default()
        };
        world.entities.push(entity(&[
            ("classname", "func_door"),
            ("model", "*1"),
            ("origin", "100 0 0"),
        ]));
        let at = |x| glam::Vec3::new(x, 0., 50.);
        let bodies = bodies(&world);
        let struck = |world: &World, at| struck_entity(world, &bodies, at).map(|body| body.model);
        assert_eq!(struck(&world, at(110.)), Some(0));
        assert_eq!(struck(&world, at(80.)), None);
        // The trace can reach a door whose face is too far from the decal to take it.
        let outside = at(110.) - glam::Vec3::Y * 4.58;
        assert_eq!(struck(&world, outside), Some(0));
        assert!(!attach(
            &mut world,
            &bodies[0],
            outside,
            (glam::Vec2::splat(40.), "poster")
        ));
        assert!(attach(
            &mut world,
            &bodies[0],
            at(110.),
            (glam::Vec2::splat(40.), "poster")
        ));
        assert_eq!(world.brush_models[0].surfaces.len(), 2);
    }

    #[test]
    #[ignore = "requires an owned installed Half-Life 2 copy"]
    fn owned_breens_poster_hangs_on_the_secret_door() {
        let root = source_assets::install::discover().unwrap();
        let config = hl2_ui::config::Config::default();
        let canvas = source_ui::canvas::Canvas::default();
        let map = "d1_trainstation_04";
        let loaded =
            crate::assets::load_with_config(&root, "hl2", map, canvas, true, &config).unwrap();
        let world = &loaded.world;
        let door = (world.entities.iter())
            .find(|e| e.get("targetname") == Some("secret_door"))
            .unwrap();
        let id: usize = door.get("model").unwrap()[1..].parse().unwrap();
        let model = world.brush_models.iter().find(|m| m.id == id).unwrap();
        let poster = |s: &Surface| s.material == "decals/decal_posterbreen";
        assert!(model.surfaces.iter().any(poster));
        assert!(!world.surfaces.iter().any(poster));
    }

    #[test]
    #[ignore = "requires an owned installed Half-Life 2 copy"]
    fn owned_decals_are_those_of_asking_every_face() {
        let root = source_assets::install::discover().unwrap();
        let vfs = Vfs::mount(&root).unwrap();
        for map in ["d1_trainstation_02", "d1_trainstation_04"] {
            let bytes = vfs.read(&format!("maps/{map}.bsp")).unwrap().unwrap();
            let bsp = source_assets::bsp::Bsp::parse(&bytes).unwrap();
            let world = bsp.world(map).unwrap();
            let runs = FaceRuns::of(&world.surfaces);
            let mut found = 0;
            for decal in world.entities.iter().filter(|e| e.class() == "infodecal") {
                let (at, size) = (decal.origin(), glam::Vec2::new(64., 128.));
                let all = modkit_core::decals::static_decal(&world.surfaces, at, size, "a");
                let near = static_decal_near((&world.surfaces, &runs), at, size, "a");
                assert_eq!(format!("{near:?}"), format!("{all:?}"), "{map} at {at}");
                found += all.len();
            }
            assert!(found > 50, "{map}: {found}");
        }
    }

    #[test]
    #[ignore = "requires an owned installed Half-Life 2 copy"]
    fn owned_train_window_cracks_attach_to_the_cars_glass() {
        // d1_trainstation_01's eight decals/glass/shot* infodecals lie on intro_train_2's
        // windows (model *28), out of the world's reach.
        let root = source_assets::install::discover().unwrap();
        let config = hl2_ui::config::Config::default();
        let canvas = source_ui::canvas::Canvas::default();
        let loaded = crate::assets::load_with_config(
            &root,
            "hl2",
            "d1_trainstation_01",
            canvas,
            true,
            &config,
        )
        .unwrap();
        let world = &loaded.world;
        let car = world
            .entities
            .iter()
            .find(|e| e.get("targetname") == Some("intro_train_2"))
            .unwrap();
        let id: usize = car.get("model").unwrap()[1..].parse().unwrap();
        let model = world.brush_models.iter().find(|m| m.id == id).unwrap();
        let cracks: Vec<_> = model
            .surfaces
            .iter()
            .filter(|s| s.material.starts_with("decals/glass/shot"))
            .collect();
        let mut names: Vec<&str> = model.surfaces.iter().map(|s| s.material.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        for name in &names {
            let m = loaded.materials.get(*name);
            eprintln!(
                "{name}: {:?}",
                m.map(|m| (
                    m.translucent,
                    m.modulate,
                    m.alpha_cutoff,
                    m.additive,
                    m.opacity
                ))
            );
        }
        let triangles: usize = cracks.iter().map(|s| s.indices.len() / 3).sum();
        eprintln!("cracks: {} pieces, {triangles} triangles", cracks.len());
        assert!(cracks.len() >= 8, "{}", cracks.len());
        assert!(
            cracks
                .iter()
                .all(|s| loaded.materials[&s.material].modulate.is_decal())
        );
    }
}
