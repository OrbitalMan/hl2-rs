//! A part of an installed model as a model of its own. The game has no model of a door handle:
//! a door's holds them all as body groups beside its panel, so only what stands in a box is kept.

use glam::{Quat, Vec3};
use modkit_core::lighting::ModelIllumination;
use modkit_core::{Surface, World};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};

/// The keyvalue with the box, the origin and whether it is mirrored; read once models are in.
pub(crate) const KEY: &str = "_model_part";

/// The triangles of a model that lie whole between `min` and `max`, about `origin`, all in the
/// model's own space.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelPart {
    min: [f32; 3],
    max: [f32; 3],
    origin: [f32; 3],
    /// Swaps its +y and -y: a door's part on the -y face comes out as one on the other.
    #[serde(default)]
    mirror: bool,
}

impl ModelPart {
    pub(crate) fn check(&self) -> Result<(), String> {
        let all = [self.min, self.max, self.origin];
        let finite = all.iter().flatten().all(|v| v.is_finite());
        match finite && (0..3).all(|i| self.min[i] < self.max[i]) {
            true => Ok(()),
            false => Err("part needs min below max on each axis and an origin".into()),
        }
    }

    /// The keyvalue's text; `mirrored` swaps its +y and -y once more.
    pub(crate) fn text(&self, mirrored: bool) -> String {
        let numbers = [self.min, self.max, self.origin];
        let numbers: Vec<String> = numbers.iter().flatten().map(f32::to_string).collect();
        format!(
            "{} {}",
            numbers.join(" "),
            u8::from(mirrored != self.mirror)
        )
    }

    fn read(text: &str) -> Option<Self> {
        let numbers = text.split_whitespace().map(str::parse::<f32>);
        let n: Vec<f32> = numbers.collect::<Result<_, _>>().ok()?;
        let three = |i: usize| n.get(i..i + 3)?.try_into().ok();
        let part = Self {
            min: three(0)?,
            max: three(3)?,
            origin: three(6)?,
            mirror: *n.get(9)? != 0.,
        };
        Some(part)
    }

    /// How far it goes along +y once turned by `yaw` degrees.
    pub(crate) fn reach(&self, yaw: f32) -> f32 {
        let turn = Quat::from_rotation_z(yaw.to_radians());
        let (min, max) = (Vec3::from(self.min), Vec3::from(self.max));
        let corners = [min, max, min.with_x(max.x), max.with_x(min.x)];
        let along = corners.map(|c| (turn * (c - Vec3::from(self.origin))).y);
        along.into_iter().fold(0., f32::max)
    }

    fn cut(&self, surfaces: &[Surface]) -> Vec<Surface> {
        let (min, max) = (Vec3::from(self.min), Vec3::from(self.max));
        let mirror = Vec3::new(1., if self.mirror { -1. } else { 1. }, 1.);
        let cut = surfaces.iter().map(|whole| {
            let mut part = Surface {
                vertices: Vec::new(),
                indices: Vec::new(),
                ..whole.clone()
            };
            // The game knows a model's surface by its source, and lights it as one.
            if let Some(source) = &mut part.flex_source {
                source.vertex_ids.clear();
            }
            let mut kept = BTreeMap::new();
            for triangle in whole.indices.as_chunks::<3>().0 {
                let inside = |i: &u32| {
                    let p = whole.vertices[*i as usize].position;
                    p.cmpge(min).all() && p.cmple(max).all()
                };
                if !triangle.iter().all(inside) {
                    continue;
                }
                let [a, b, c] = *triangle;
                for i in if self.mirror { [a, c, b] } else { [a, b, c] } {
                    let index = *kept.entry(i).or_insert_with(|| {
                        let mut v = whole.vertices[i as usize].clone();
                        v.position = (v.position - Vec3::from(self.origin)) * mirror;
                        v.normal *= mirror;
                        // It has no bones, and stands as the model was made.
                        v.skin = None;
                        part.vertices.push(v);
                        let own = whole.flex_source.as_ref();
                        let own = own.and_then(|s| s.vertex_ids.get(i as usize));
                        if let Some((source, id)) = part.flex_source.as_mut().zip(own) {
                            source.vertex_ids.push(*id);
                        }
                        part.vertices.len() as u32 - 1
                    });
                    part.indices.push(index);
                }
            }
            part
        });
        cut.filter(|s| !s.indices.is_empty()).collect()
    }
}

/// Gives the entities with [`KEY`] their part in place of the whole model.
pub(crate) fn grant(world: &mut World) {
    let mut missing = BTreeSet::new();
    for instance in &mut world.model_instances {
        let entity = instance.entity.and_then(|id| world.entities.get(id));
        let Some(text) = entity.and_then(|e| e.get(KEY)) else {
            continue;
        };
        let whole = instance.asset_key();
        let mut own = DefaultHasher::new();
        (instance.body, text).hash(&mut own);
        // Each part is drawn as a body that no model has, the same one in every load, so that a
        // live reload does not take the part of another edit for it.
        instance.body = (own.finish() & 0x3fff_ffff) as i32 | 0x4000_0000;
        let key = instance.asset_key();
        if world.model_assets.contains_key(&key) {
            continue;
        }
        let read = ModelPart::read(text);
        let surfaces = world.model_assets.get(&whole);
        let cut = read.zip(surfaces).map(|(part, s)| part.cut(s));
        let cut = cut.unwrap_or_default();
        if cut.is_empty() {
            missing.insert(format!("{whole}: nothing in the part {text}"));
        }
        // Lit where it stands, not where the whole model takes its light.
        let flags = world.illumination.get(&whole).map_or(0, |i| i.flags);
        let position = Vec3::ZERO;
        world
            .illumination
            .insert(key.clone(), ModelIllumination { position, flags });
        world.model_assets.insert(key, cut);
    }
    world.warnings.extend(missing);
}

#[cfg(test)]
mod tests {
    use super::*;
    use modkit_core::{Entity, ModelInstance, Vertex};

    fn triangle(material: &str, at: Vec3) -> Surface {
        let vertex = |p: Vec3| Vertex {
            position: at + p,
            uv: glam::Vec2::ZERO,
            color: [255; 4],
            light_uv: glam::Vec2::ZERO,
            skin: Some(modkit_core::animation::Weights {
                bones: [0; 3],
                weights: [1., 0., 0.],
            }),
            normal: Vec3::Y,
        };
        Surface {
            background: false,
            material: material.into(),
            lightmap: None,
            vertices: [Vec3::ZERO, Vec3::X, Vec3::Z].map(vertex).to_vec(),
            indices: vec![0, 1, 2],
            flex_source: Some(modkit_core::FlexSource {
                bodypart: 0,
                model: 0,
                mesh: 0,
                vertex_ids: vec![7, 8, 9],
                tangents: Vec::new(),
                baked_vertices: Vec::new(),
            }),
        }
    }

    fn world(texts: &[&str]) -> World {
        let place = |(id, text): (usize, &&str)| ModelInstance {
            background: false,
            model: "models/door.mdl".into(),
            origin: Vec3::ZERO,
            angles: Vec3::ZERO,
            skin: 0,
            body: i32::from(!text.is_empty()),
            scale: 1.,
            kind: "prop_dynamic".into(),
            solid: false,
            solid_mode: None,
            entity: Some(id),
            look: String::new(),
        };
        let own = |text: &&str| Entity {
            properties: vec![(KEY.into(), (*text).into())],
        };
        let door = [("panel", Vec3::ZERO), ("knob", Vec3::new(40., 1., 5.))];
        let door = door.map(|(m, at)| triangle(m, at)).to_vec();
        let mut world = World {
            model_instances: texts.iter().enumerate().map(place).collect(),
            entities: texts.iter().map(own).collect(),
            ..Default::default()
        };
        for i in &world.model_instances {
            world.model_assets.insert(i.asset_key(), door.clone());
        }
        world
    }

    #[test]
    fn a_part_is_cut_out_about_its_origin_and_mirrored() {
        let part = ModelPart {
            min: [39., 0., 4.],
            max: [42., 2., 7.],
            origin: [40., 0., 5.],
            mirror: false,
        };
        let mut world = world(&[&part.text(false), &part.text(true), &part.text(false)]);
        let whole = world.model_instances[0].asset_key();
        grant(&mut world);
        let keys: Vec<_> = (world.model_instances.iter())
            .map(ModelInstance::asset_key)
            .collect();
        assert_eq!(keys[0], keys[2]);
        assert_ne!(keys[0], keys[1]);
        assert_eq!(world.model_assets[&whole].len(), 2, "the door stays whole");
        for (key, side) in [(&keys[0], 1.), (&keys[1], -1.)] {
            let [knob] = &world.model_assets[key][..] else {
                panic!("one surface")
            };
            assert_eq!(knob.material, "knob");
            let source = knob.flex_source.as_ref().expect("lit as a model");
            assert_eq!(source.vertex_ids.len(), 3);
            assert_eq!(source.vertex_ids[knob.indices[0] as usize], 7);
            let corner = |n: usize| &knob.vertices[knob.indices[n] as usize];
            assert_eq!(corner(0).position, Vec3::Y * side);
            assert_eq!(corner(0).normal, Vec3::Y * side);
            assert!(knob.vertices.iter().all(|v| v.skin.is_none()));
            // It still faces the way it is wound.
            let [a, b, c] = [0, 1, 2].map(|n| corner(n).position);
            assert_eq!((b - a).cross(c - a).y, -side);
        }
        assert!(world.warnings.is_empty());
    }

    #[test]
    fn a_part_that_is_not_there_is_told_and_draws_nothing() {
        let mut world = world(&["0 50 0 1 51 1 0 0 0 0", "wrong"]);
        grant(&mut world);
        assert_eq!(world.warnings.len(), 2);
        for i in &world.model_instances {
            assert!(world.model_assets[&i.asset_key()].is_empty());
        }
    }
}
