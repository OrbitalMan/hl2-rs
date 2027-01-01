use super::{geometry::ModelLevels, prefetch, rotation};
use crate::bsp::prop_light::PropLight;
use crate::vpk::Vfs;
use anyhow::{Context, Result};
use glam::{Mat3, Vec2, Vec3};
use modkit_core::{
    lighting::{LightState, ModelIllumination, PropLamps, Reach},
    ModelInstance, Surface, Vertex, World,
};
use std::collections::BTreeMap;

pub(super) type PropBatchKey = (String, Option<usize>, bool, Option<usize>);

pub(super) fn nearest_cubemap(origins: &[Vec3], point: Vec3) -> Option<usize> {
    origins
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            a.distance_squared(point)
                .total_cmp(&b.distance_squared(point))
        })
        .map(|(index, _)| index)
}

/// Flatten a VHV's strip-group records into owned gamma-space RGBA colors.
fn baked_color_table(lighting: &crate::vhv::VertexLighting<'_>) -> Vec<Vec<[u8; 4]>> {
    lighting
        .meshes
        .iter()
        .map(|mesh| mesh.colors().map(|[r, g, b]| [r, g, b, 255]).collect())
        .collect()
}

/// Scales a gamma-space RGBA vertex color by a precomputed gamma-space tint multiplier
/// (`linear_tint.powf(1.0 / 2.2)`).
fn tint_gamma_color([r, g, b, a]: [u8; 4], gamma_scale: [f32; 3]) -> [u8; 4] {
    [
        (f32::from(r) * gamma_scale[0]).round().clamp(0., 255.) as u8,
        (f32::from(g) * gamma_scale[1]).round().clamp(0., 255.) as u8,
        (f32::from(b) * gamma_scale[2]).round().clamp(0., 255.) as u8,
        a,
    ]
}

/// Look up one baked vertex color. `source` is the (VHV record ordinal,
/// strip-group vertex index) pair recorded by the geometry reader. Anything
/// missing falls back to the probe light cache.
fn baked_color(
    table: Option<&[Vec<[u8; 4]>]>,
    source: Option<(u32, u16)>,
    gamma_scale: Option<[f32; 3]>,
) -> Option<[u8; 4]> {
    let (ordinal, index) = source?;
    let table = table?;
    let mesh = table.get(usize::try_from(ordinal).ok()?)?;
    let color = mesh.get(usize::from(index)).copied()?;
    Some(match gamma_scale {
        Some(scale) => tint_gamma_color(color, scale),
        None => color,
    })
}

/// The light of one static prop.
pub(super) struct Lit {
    cubemap: Option<usize>,
    reach: Option<Reach>,
    steady: Option<LightState>,
    /// The colors of its VHV, if it has one.
    baked: Option<Vec<Vec<[u8; 4]>>>,
}

/// The light of every static prop that is shown, by its place. Rays are traced for those without
/// baked vertices, which takes longer than all else about them: on all cores.
pub(super) fn light_all(
    world: &World,
    vfs: &Vfs,
    models: &BTreeMap<prefetch::ModelKey, ModelLevels>,
    sampler: Option<&PropLight<'_>>,
) -> BTreeMap<usize, Lit> {
    let props = world.model_instances.iter().enumerate();
    let props = props.filter(|(i, instance)| {
        instance.entity.is_none() && !world.removed_static_props.contains(i)
    });
    let props = props.filter_map(|(i, instance)| {
        let key = (instance.model.to_lowercase(), instance.skin, instance.body);
        Some((i, instance, models.get(&key)?))
    });
    let props: Vec<_> = props.collect();
    let lit = prefetch::parallel_map(&props, |(index, instance, model)| {
        let known = world.illumination.get(&instance.asset_key()).copied();
        let model = (known.unwrap_or(model.illumination), model.checksum);
        Lit::of(world, vfs, (*index, instance), model, sampler)
    });
    props.iter().map(|(index, ..)| *index).zip(lit).collect()
}

impl Lit {
    pub(super) fn of(
        world: &World,
        vfs: &Vfs,
        (index, instance): (usize, &ModelInstance),
        (illumination, checksum): (ModelIllumination, u32),
        sampler: Option<&PropLight<'_>>,
    ) -> Self {
        let rotate = rotation(instance.angles);
        let probe = prop_probe_origin(world, index, rotate, illumination.position);
        // The pak-mounted VFS holds one VHV per BSP static-prop ordinal.
        let vhv = vfs.read(&format!("sp_{index}.vhv")).ok().flatten();
        let baked = vhv
            .as_deref()
            .and_then(|data| crate::vhv::parse(data).ok())
            .filter(|lighting| lighting.checksum == checksum);
        // A valid VHV already includes the reflected light. Styled lamps are drawn separately.
        // The sampler reads the light as the map was compiled, so light that was tinted since comes
        // from the map's samples, which are tinted too and have what added lamps hand on.
        let data = world.lighting.as_deref();
        let reach = data.map(|data| {
            let ambient = sampler
                .filter(|_| baked.is_none() && world.light_tint.is_none())
                .and_then(|s| s.ambient(data, probe));
            data.reach_with_ambient(probe, ambient)
        });
        let steady = data.zip(reach.as_ref()).map(|(data, reach)| {
            let mut state = reach.steady().clone();
            if illumination.ambient_boost() {
                data.boost(&mut state, probe);
            }
            state
        });
        Lit {
            cubemap: nearest_cubemap(&world.cubemap_origins, probe),
            reach,
            steady,
            baked: baked.as_ref().map(baked_color_table),
        }
    }
}

/// The geometry of one static prop and its light.
pub(super) struct StaticPropGeometry<'a> {
    pub root: &'a [Surface],
    /// The lamps of the map's static props so far.
    pub lamps: &'a mut PropLamps,
    pub lit: Lit,
}

/// The map's surfaces with its static props in them, the cube map of each, and the props' lamps.
pub(super) fn store(world: &mut World, batches: BTreeMap<PropBatchKey, Surface>, lamps: PropLamps) {
    world.prop_lamps = lamps;
    world.surface_cubemap_probes.clear();
    world.surfaces = Vec::with_capacity(batches.len());
    for ((_, _, _, cubemap), surface) in batches {
        let surface_index = world.surfaces.len();
        if let Some(origin) = cubemap.and_then(|c| world.cubemap_origins.get(c).copied()) {
            world.surface_cubemap_probes.insert(surface_index, origin);
        }
        world.surfaces.push(surface);
    }
    if !world.removed_static_props.is_empty() {
        drop_removed(world);
    }
}

pub(super) fn append_static_prop_surfaces(
    world: &World,
    instance: &ModelInstance,
    geometry: StaticPropGeometry<'_>,
    batches: &mut BTreeMap<PropBatchKey, Surface>,
) {
    let StaticPropGeometry { root, lamps, lit } = geometry;
    let Lit {
        cubemap,
        reach,
        steady,
        baked,
    } = lit;
    let rotate = rotation(instance.angles);
    let light_uv = reach.map_or(Vec2::ZERO, |reach| lamps.list(&reach));
    let gamma_scale = world
        .light_tint
        .map(|tint| tint.map(|c| c.max(0.).powf(1. / 2.2)));
    for surface in root {
        let material = match instance.look.is_empty() {
            true => surface.material.clone(),
            false => modkit_core::look::carry(&instance.look, &surface.material),
        };
        let out = batches
            .entry((
                material.clone(),
                surface.lightmap,
                instance.background,
                cubemap,
            ))
            .or_insert_with(|| Surface {
                flex_source: None,
                background: instance.background,
                material,
                lightmap: surface.lightmap,
                vertices: Vec::new(),
                indices: Vec::new(),
            });
        let base = out.vertices.len() as u32;
        out.vertices
            .extend(surface.vertices.iter().enumerate().map(|(vi, v)| {
                let position = instance.origin + rotate * (v.position * instance.scale);
                let normal = (rotate * v.normal).normalize_or_zero();
                let source = surface
                    .flex_source
                    .as_ref()
                    .and_then(|flex| flex.baked_vertices.get(vi).copied());
                let color =
                    baked_color(baked.as_deref(), source, gamma_scale).unwrap_or_else(|| {
                        steady
                            .as_ref()
                            .map_or(v.color, |state| lit_color(state, position, normal))
                    });
                Vertex {
                    position,
                    normal,
                    color,
                    light_uv,
                    ..v.clone()
                }
            }));
        out.indices.extend(surface.indices.iter().map(|i| base + i));
    }
}

pub(super) fn prop_probe_origin(
    world: &World,
    index: usize,
    rotate: Mat3,
    illumination: Vec3,
) -> Vec3 {
    world
        .static_prop_lighting_origins
        .get(&index)
        .copied()
        .unwrap_or_else(|| {
            let prop = &world.model_instances[index];
            prop.origin + rotate * (illumination * prop.scale)
        })
}

/// Linear vertex lighting as a gamma-encoded byte color (the world shader
/// multiplies gamma-space texels, then linearizes).
pub fn lit_color(
    state: &modkit_core::lighting::LightState,
    position: Vec3,
    normal: Vec3,
) -> [u8; 4] {
    let light = if normal == Vec3::ZERO {
        state.ambient.iter().copied().sum::<Vec3>() / 6.
    } else {
        state.static_vertex_light(position, normal)
    };
    let byte = |c: f32| (c.max(0.).powf(1. / 2.2) * 255.).round().min(255.) as u8;
    [byte(light.x), byte(light.y), byte(light.z), 255]
}

/// studiohdr_t illumposition (offset 92) and flags (offset 152).
pub fn read_illumination(
    vfs: &Vfs,
    model: &str,
) -> Result<modkit_core::lighting::ModelIllumination> {
    let mdl = vfs.read(model)?.context("model missing")?;
    super::geometry::studio_illumination(&mdl)
}

/// Takes the removed static props out, once the rest have been matched with their baked
/// lighting by number.
pub(super) fn drop_removed(world: &mut modkit_core::World) {
    let removed = std::mem::take(&mut world.removed_static_props);
    let mut index = 0;
    world.model_instances.retain(|_| {
        index += 1;
        !removed.contains(&(index - 1))
    });
    let origins = std::mem::take(&mut world.static_prop_lighting_origins);
    world.static_prop_lighting_origins = (origins.into_iter())
        .filter(|(index, _)| !removed.contains(index))
        .map(|(index, origin)| (index - removed.range(..index).count(), origin))
        .collect();
}

#[cfg(test)]
mod tests {
    use super::{baked_color, baked_color_table};

    #[test]
    #[ignore = "requires owned HL2 installation"]
    fn owned_station03_window_probe() {
        let vfs = crate::vpk::Vfs::mount(&crate::install::discover().unwrap()).unwrap();
        let bytes = vfs.read("maps/d1_trainstation_03.bsp").unwrap().unwrap();
        let bsp = crate::bsp::Bsp::parse_with(&bytes, true).unwrap();
        let data = bsp.model_lighting_with(true).unwrap();
        let prop = &bsp.static_props[39];
        let levels =
            super::super::geometry::read_model_levels(&vfs, &prop.model, prop.skin, prop.body, 0)
                .unwrap();
        let rotation = super::rotation(prop.angles);
        let point = prop.origin + rotation * (levels.illumination.position * prop.scale);
        let leaf = data.reach(point);
        let sampler = crate::bsp::prop_light::PropLight::new(&bsp);
        let cube = sampler.ambient(&data, point).unwrap();
        let prop_light = data.reach_with_ambient(point, Some(cube));
        let sun = data
            .lights
            .iter()
            .find(|l| l.kind == modkit_core::lighting::EmitType::Sky)
            .unwrap();
        assert!(!data.sees_sky(point, -sun.normal));
        let window = prop_light.steady().ambient;
        eprintln!("static {window:?}, leaf {:?}", leaf.steady().ambient);
        assert!(window[0].x > leaf.steady().ambient[0].x);
        assert!(window[4].x > window[2].x);
    }

    #[test]
    fn baked_color_looks_up_strip_group_records() {
        let table = vec![vec![[1, 2, 3, 255], [4, 5, 6, 255]], vec![[7, 8, 9, 255]]];
        assert_eq!(
            baked_color(Some(&table), Some((0, 0)), None),
            Some([1, 2, 3, 255])
        );
        assert_eq!(
            baked_color(Some(&table), Some((0, 1)), None),
            Some([4, 5, 6, 255])
        );
        assert_eq!(
            baked_color(Some(&table), Some((1, 0)), None),
            Some([7, 8, 9, 255])
        );
    }

    #[test]
    fn baked_color_falls_back_on_missing_or_out_of_range_sources() {
        let table = vec![vec![[1, 2, 3, 255]]];
        for source in [None, Some((u32::MAX, 0)), Some((1, 0)), Some((0, 1))] {
            assert_eq!(baked_color(Some(&table), source, None), None);
            assert_eq!(baked_color(None, source, None), None);
        }
    }

    #[test]
    fn baked_color_table_flattens_vhv_records_in_file_order() {
        // The synthetic file in vhv.rs holds records with 1, 2 and 0 colors.
        let data = crate::vhv::tests::synthetic_file();
        let lighting = crate::vhv::parse(&data).unwrap();
        assert_eq!(
            baked_color_table(&lighting),
            vec![
                vec![[3, 2, 1, 255]],
                vec![[6, 5, 4, 255], [9, 8, 7, 255]],
                vec![],
            ]
        );
    }

    #[test]
    #[ignore = "requires owned Half-Life 2 installation"]
    fn owned_background_static_prop_baked_colors_reach_batch_vertices() {
        use crate::{bsp::Bsp, install, vpk::Vfs};
        use modkit_core::World;
        use std::collections::BTreeMap;

        let install = install::discover().unwrap();
        let mut vfs = Vfs::mount_game(&install, "episodic").unwrap();
        let map = vfs.read("maps/ep1_background01.bsp").unwrap().unwrap();
        let bsp = Bsp::parse(&map).unwrap();
        vfs.mount_pak(bsp.lump(40)).unwrap();

        let mut checked = 0usize;
        for (index, prop) in bsp.static_props.iter().enumerate().take(6) {
            let data = vfs.read(&format!("sp_{index}.vhv")).unwrap().unwrap();
            let lighting = crate::vhv::parse(&data).unwrap();
            let levels = super::super::geometry::read_model_levels(
                &vfs,
                &prop.model,
                prop.skin,
                prop.body,
                0,
            )
            .unwrap();
            assert_eq!(lighting.checksum, levels.checksum, "sp_{index}");

            let mut expected: BTreeMap<String, Vec<[u8; 4]>> = BTreeMap::new();
            for surface in &levels.root {
                let flex = surface.flex_source.as_ref().unwrap();
                let colors = flex.baked_vertices.iter().map(|&(ordinal, group)| {
                    let lookup = || {
                        let mesh = lighting.meshes.get(usize::try_from(ordinal).ok()?)?;
                        let [r, g, b] = mesh.colors().nth(usize::from(group))?;
                        Some([r, g, b, 255])
                    };
                    lookup().unwrap_or([180, 180, 180, 255])
                });
                expected
                    .entry(surface.material.clone())
                    .or_default()
                    .extend(colors);
            }

            let world = World {
                model_instances: vec![prop.clone()],
                static_prop_lighting_origins: [(index, prop.origin)].into_iter().collect(),
                ..Default::default()
            };
            let mut batches = BTreeMap::new();
            super::append_static_prop_surfaces(
                &world,
                prop,
                super::StaticPropGeometry {
                    root: &levels.root,
                    lamps: &mut Default::default(),
                    lit: super::Lit::of(
                        &world,
                        &vfs,
                        (index, prop),
                        (levels.illumination, levels.checksum),
                        None,
                    ),
                },
                &mut batches,
            );
            assert!(!batches.is_empty(), "sp_{index}");
            for batch in batches.values() {
                assert_eq!(
                    batch.vertices.iter().map(|v| v.color).collect::<Vec<_>>(),
                    expected[&batch.material],
                    "sp_{index} {}",
                    batch.material,
                );
            }
            checked += 1;
        }
        assert!(checked > 0);
    }

    /// With one prop taken out, every other one keeps its place, light and all.
    #[test]
    #[ignore = "requires owned Half-Life 2 installation"]
    fn owned_props_keep_their_light_when_one_is_removed() {
        use crate::{bsp::Bsp, install, vpk::Vfs};
        let install = install::discover().unwrap();
        let mut vfs = Vfs::mount_game(&install, "episodic").unwrap();
        let map = vfs.read("maps/ep1_background01.bsp").unwrap().unwrap();
        let bsp = Bsp::parse(&map).unwrap();
        vfs.mount_pak(bsp.lump(40)).unwrap();
        let load = |removed: Option<usize>| {
            let mut world = modkit_core::World {
                model_instances: bsp.static_props.clone(),
                removed_static_props: removed.into_iter().collect(),
                ..Default::default()
            };
            super::super::append_models_lod(&mut world, &vfs, 0);
            let mut vertices: Vec<_> = (world.surfaces.iter())
                .flat_map(|s| s.vertices.iter().map(|v| (s.material.clone(), v)))
                .map(|(m, v)| (m, v.position.to_array().map(f32::to_bits), v.color))
                .collect();
            vertices.sort();
            (world, vertices)
        };
        let (_, all) = load(None);
        let (world, rest) = load(Some(3));
        assert_eq!(world.model_instances.len(), bsp.static_props.len() - 1);
        assert!(world.removed_static_props.is_empty());
        assert_eq!(world.model_instances[3].origin, bsp.static_props[4].origin);
        assert!(!rest.is_empty() && rest.len() < all.len());
        let mut all = all.iter();
        assert!(rest.iter().all(|v| all.any(|a| a == v)));
    }

    #[test]
    fn baked_color_applies_light_tint_in_linear_space() {
        let table = vec![vec![[200, 200, 200, 255]]];
        assert_eq!(
            super::baked_color(Some(&table), Some((0, 0)), None),
            Some([200, 200, 200, 255])
        );
        // Linear tint [0.05, 0.1, 0.25] -> gamma multipliers ~[0.256, 0.351, 0.533].
        let gamma_scale = [0.05f32, 0.1, 0.25].map(|c| c.powf(1. / 2.2));
        let tinted = super::baked_color(Some(&table), Some((0, 0)), Some(gamma_scale)).unwrap();
        assert!(tinted[0] < tinted[1] && tinted[1] < tinted[2] && tinted[2] < 120);
        assert_eq!(tinted[3], 255);
    }

    #[test]
    fn lighting_origins_follow_their_props() {
        use glam::Vec3;
        let mut world = modkit_core::World {
            static_prop_lighting_origins: [(0, Vec3::X), (2, Vec3::Y), (5, Vec3::Z)].into(),
            removed_static_props: [1, 2].into(),
            ..Default::default()
        };
        super::drop_removed(&mut world);
        let left = [(0, Vec3::X), (3, Vec3::Z)].into();
        assert_eq!(world.static_prop_lighting_origins, left);
    }

    #[test]
    fn a_looked_static_prop_is_batched_apart_from_its_twin() {
        let root = [modkit_core::Surface {
            background: false,
            material: "a/b".into(),
            lightmap: None,
            vertices: Vec::new(),
            indices: Vec::new(),
            flex_source: None,
        }];
        let prop = |look: &str| modkit_core::ModelInstance {
            model: "m.mdl".into(),
            scale: 1.,
            look: look.into(),
            ..Default::default()
        };
        let world = modkit_core::World {
            model_instances: vec![prop(""), prop("?glow=1")],
            ..Default::default()
        };
        let mut batches = Default::default();
        for (index, instance) in world.model_instances.iter().enumerate() {
            let (vfs, model) = (crate::vpk::Vfs::default(), Default::default());
            let geometry = super::StaticPropGeometry {
                root: &root,
                lamps: &mut Default::default(),
                lit: super::Lit::of(&world, &vfs, (index, instance), model, None),
            };
            super::append_static_prop_surfaces(&world, instance, geometry, &mut batches);
        }
        let names: Vec<_> = batches.values().map(|s| s.material.as_str()).collect();
        assert_eq!(names, ["a/b", "a/b?glow=1"]);
    }

    #[test]
    #[ignore = "requires owned Half-Life 2 installation"]
    fn owned_props_without_baked_light_are_tinted_with_the_map() {
        use crate::{bsp::Bsp, install, vpk::Vfs};
        let vfs = Vfs::mount_game(&install::discover().unwrap(), "hl2").unwrap();
        let map = vfs.read("maps/d1_trainstation_02.bsp").unwrap().unwrap();
        let bsp = Bsp::parse(&map).unwrap();
        let mean = |tint: Option<f32>| {
            let mut lighting = bsp.model_lighting().unwrap();
            for cube in lighting.ambient.iter_mut().map(|s| &mut s.cube) {
                cube.iter_mut().for_each(|c| *c *= tint.unwrap_or(1.));
            }
            for light in &mut lighting.lights {
                light.intensity *= tint.unwrap_or(1.);
            }
            let mut world = modkit_core::World {
                model_instances: bsp.static_props.clone(),
                lighting: Some(std::sync::Arc::new(lighting)),
                light_tint: tint.map(|t| [t; 3]),
                ..Default::default()
            };
            super::super::append_map_models(&mut world, &vfs, 0, Some(&bsp));
            let light = |v: &modkit_core::Vertex| (f32::from(v.color[1]) / 255.).powf(2.2);
            let all = world.surfaces.iter().flat_map(|s| &s.vertices);
            all.clone().map(light).sum::<f32>() / all.count() as f32
        };
        let ratio = mean(Some(0.1)) / mean(None);
        assert!((0.07..0.14).contains(&ratio), "{ratio}");
    }

    /// The light in a prop's vertices is there whatever happens to the lamps; these it names.
    #[test]
    fn a_props_vertices_hold_its_steady_light_and_name_its_lamps() {
        use glam::{Vec2, Vec3};
        use modkit_core::lighting::{EmitType, LightLeaf, LightingData, WorldLight};
        let light = |style: i32| WorldLight {
            origin: Vec3::Z * 100.,
            intensity: Vec3::splat(2500.),
            normal: Vec3::ZERO,
            kind: EmitType::Point,
            style,
            stopdot: 0.,
            stopdot2: 0.,
            exponent: 0.,
            radius: 0.,
            attenuation: [0., 0., 1.],
            flags: 0,
        };
        let open = LightLeaf {
            contents: 0,
            flags: 0,
            mins: Vec3::splat(-500.),
            maxs: Vec3::splat(500.),
            ambient_count: 0,
            ambient_first: 0,
            sky_faces: Vec::new(),
            brushes: Vec::new(),
        };
        let vertex = modkit_core::Vertex {
            position: Vec3::ZERO,
            uv: Vec2::ZERO,
            color: [0; 4],
            light_uv: Vec2::ZERO,
            skin: None,
            normal: Vec3::Z,
        };
        let root = [modkit_core::Surface {
            background: false,
            material: "a/b".into(),
            lightmap: None,
            vertices: vec![vertex],
            indices: vec![0, 0, 0],
            flex_source: None,
        }];
        let shown = |lights: Vec<WorldLight>| {
            let world = modkit_core::World {
                model_instances: vec![modkit_core::ModelInstance {
                    model: "m.mdl".into(),
                    scale: 1.,
                    ..Default::default()
                }],
                lighting: Some(std::sync::Arc::new(LightingData {
                    root: -1,
                    leaves: vec![open.clone()],
                    lights,
                    ..Default::default()
                })),
                ..Default::default()
            };
            let (mut batches, mut lamps) = Default::default();
            let (vfs, model) = (crate::vpk::Vfs::default(), Default::default());
            let instance = &world.model_instances[0];
            let geometry = super::StaticPropGeometry {
                root: &root,
                lamps: &mut lamps,
                lit: super::Lit::of(&world, &vfs, (0, instance), model, None),
            };
            super::append_static_prop_surfaces(&world, instance, geometry, &mut batches);
            let vertex = batches.values().next().unwrap().vertices[0].clone();
            (vertex.color, vertex.light_uv, lamps.lamps)
        };
        let (steady, none, _) = shown(vec![light(0)]);
        assert_eq!(
            (steady[0], none),
            (136, Vec2::ZERO),
            "a quarter, as a gamma value"
        );
        let (color, list, lamps) = shown(vec![light(0), light(36)]);
        assert_eq!((color, list, lamps), (steady, Vec2::new(0., 1.), vec![1]));
    }
}
