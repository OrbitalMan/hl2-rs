//! What the floors and walls in the light of a style's lamps hand on to the map's own light
//! samples: what stands in the shade of a lamp, or has its middle inside a wall, has only that.

use super::keep::Cubes;
use super::{Gather, Light, shine};
use crate::geometry::Aabb;
use glam::Vec3;
use modkit_core::World;
use modkit_core::lighting::{CUBE_AXES, LightingData};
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

/// The map's light samples: their numbers, and where they are.
pub(super) fn places(lighting: &LightingData) -> Vec<(usize, Vec3)> {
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
    all
}

/// The `light` of so many looks, evenly to all sides, on the sides of a cube.
pub(super) fn cube_of(looks: usize, light: impl Fn(Vec3) -> Vec3) -> [Vec3; 6] {
    let (mut cube, mut all) = ([Vec3::ZERO; 6], [0.; 6]);
    let turn = std::f32::consts::PI * (3. - 5f32.sqrt());
    for n in 0..looks {
        let z = 1. - (2. * n as f32 + 1.) / looks as f32;
        let (sin, cos) = (n as f32 * turn).sin_cos();
        let look = (Vec3::new(cos, sin, 0.) * (1. - z * z).sqrt()).with_z(z);
        let light = light(look);
        for (k, axis) in CUBE_AXES.into_iter().enumerate() {
            let weight = look.dot(axis).max(0.);
            cube[k] += light * weight;
            all[k] += weight;
        }
    }
    std::array::from_fn(|k| cube[k] / all[k])
}

/// Whether what the faces in a room hand on is another than in the last bake.
pub(super) type Another<'a> = &'a (dyn Fn(Aabb) -> bool + Sync);

impl Light {
    /// Whether a room's faces may hand on some of it.
    pub(super) fn hands_on(&self, room: Aabb) -> bool {
        self.added && self.style == 0 && self.comes_to(room)
    }
}

impl Gather<'_> {
    /// What each of the map's samples gets, of those that get any. `last`: what they got, and
    /// where that is another.
    pub(super) fn handed_to_samples(
        &self,
        world: &World,
        last: Option<(&Cubes, Another)>,
    ) -> Cubes {
        let Some(lighting) = world
            .lighting
            .as_deref()
            .filter(|_| !self.lights.is_empty())
        else {
            return Vec::new();
        };
        let all = places(lighting);
        let (had, another) = last.unzip();
        let had: BTreeMap<usize, [Vec3; 6]> = had.into_iter().flatten().copied().collect();
        let lit = self.crew.each(&all, |&(i, p)| {
            match another.is_some_and(|another| !another(around(p))) {
                true => (i, had.get(&i).copied().unwrap_or_default()),
                false => (i, self.handed_to(p)),
            }
        });
        let some = lit.into_iter();
        some.filter(|(_, cube)| *cube != [Vec3::ZERO; 6]).collect()
    }

    /// The light of the lamps by way of the faces around a point, on the sides of a cube there.
    pub(super) fn handed_to(&self, p: Vec3) -> [Vec3; 6] {
        let around = around(p);
        let lamps = self.lights.iter().filter(|lamp| lamp.comes_to(around));
        let lamps: Vec<&Light> = lamps.collect();
        if lamps.is_empty() {
            return [Vec3::ZERO; 6];
        }
        cube_of(LOOKS, |look| match self.scene.lit_face((p, look)) {
            Some((face, p)) => self.on(&lamps, p, face.normal) * face.reflects,
            None => Vec3::ZERO,
        })
    }

    /// The light straight from the lamps at a point of a face.
    fn on(&self, lamps: &[&Light], p: Vec3, normal: Vec3) -> Vec3 {
        let light = lamps
            .iter()
            .map(|lamp| shine(lamp, &self.scene, &[p + normal], &[normal; 4]).0[0]);
        light.sum()
    }
}
