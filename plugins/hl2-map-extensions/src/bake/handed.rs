//! What the floors and walls in the light of a style's lamps hand on to the map's own light
//! samples: what stands in the shade of a lamp, or has its middle inside a wall, has only that.

use super::keep::Cubes;
use super::{Gather, Light, in_parallel, shine};
use crate::geometry::Aabb;
use glam::Vec3;
use modkit_core::World;
use modkit_core::lighting::CUBE_AXES;
use std::collections::BTreeMap;

/// Looks from a sample, evenly to all sides.
const LOOKS: usize = 56;
/// How far from a sample the faces can be that count: farther ones hand on little of a lamp.
const REACH: f32 = 512.;

/// The room whose faces count for a sample.
fn around(p: Vec3) -> Aabb {
    Aabb {
        min: p - REACH,
        max: p + REACH,
    }
}

impl Gather<'_> {
    /// What each of the map's samples gets, of those that get any. `last`: what they got, and the
    /// lamps that are others since.
    pub(super) fn handed_to_samples(
        &self,
        world: &World,
        last: Option<(&Cubes, Vec<Light>)>,
    ) -> Cubes {
        let Some(lighting) = world
            .lighting
            .as_deref()
            .filter(|_| !self.lights.is_empty())
        else {
            return Vec::new();
        };
        let mut all = Vec::new();
        for leaf in &lighting.leaves {
            let first = usize::from(leaf.ambient_first);
            for i in first..first + usize::from(leaf.ambient_count) {
                let Some(sample) = lighting.ambient.get(i) else {
                    break;
                };
                let part = Vec3::from_array(sample.position.map(f32::from)) / 255.;
                all.push((i, leaf.mins + (leaf.maxs - leaf.mins) * part));
            }
        }
        let (had, others) = last.unzip();
        let had: BTreeMap<usize, [Vec3; 6]> = had.into_iter().flatten().copied().collect();
        let lit = in_parallel(&all, |&(i, p)| {
            let lit = |lamp: &Light| lamp.added && lamp.style == 0 && lamp.comes_to(around(p));
            let same = (others.as_ref()).is_some_and(|others| !others.iter().any(lit));
            match same {
                true => (i, had.get(&i).copied().unwrap_or_default()),
                false => (i, self.handed_to(p)),
            }
        });
        let some = lit.into_iter();
        some.filter(|(_, cube)| *cube != [Vec3::ZERO; 6]).collect()
    }

    /// The light of the lamps by way of the faces around a point, on the sides of a cube there.
    pub(super) fn handed_to(&self, p: Vec3) -> [Vec3; 6] {
        let mut cube = [Vec3::ZERO; 6];
        let around = around(p);
        let lamps = self.lights.iter().filter(|lamp| lamp.comes_to(around));
        let lamps: Vec<&Light> = lamps.collect();
        if lamps.is_empty() {
            return cube;
        }
        let mut all = [0.; 6];
        let turn = std::f32::consts::PI * (3. - 5f32.sqrt());
        for n in 0..LOOKS {
            let z = 1. - (2. * n as f32 + 1.) / LOOKS as f32;
            let (sin, cos) = (n as f32 * turn).sin_cos();
            let look = (Vec3::new(cos, sin, 0.) * (1. - z * z).sqrt()).with_z(z);
            let light = match self.scene.lit_face((p, look)) {
                Some((face, p)) => self.on(&lamps, p, face.normal) * face.reflects,
                None => Vec3::ZERO,
            };
            for (k, axis) in CUBE_AXES.into_iter().enumerate() {
                let weight = look.dot(axis).max(0.);
                cube[k] += light * weight;
                all[k] += weight;
            }
        }
        std::array::from_fn(|k| cube[k] / all[k])
    }

    /// The light straight from the lamps at a point of a face.
    fn on(&self, lamps: &[&Light], p: Vec3, normal: Vec3) -> Vec3 {
        let light = lamps
            .iter()
            .map(|lamp| shine(lamp, &self.scene, &[p + normal], &[normal; 4]).0[0]);
        light.sum()
    }
}
