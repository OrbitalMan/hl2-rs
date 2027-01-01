//! Light samples for the spaces a file adds, which the map has none for: what moving things take
//! their light from there, with the layers of lamps and doors as the walls have them.

use super::carried::Stays;
use super::doors::{Numbers, Solved};
use super::layers::Circuit;
use super::{Gather, layers};
use glam::Vec3;
use modkit_core::world_extension::{AmbientVolume, ModelAmbient};

/// How far apart samples are across a volume.
const APART: f32 = 64.;
/// Their heights over its floor: a crouched and a standing body's middle.
const HEIGHTS: [f32; 2] = [40., 88.];

impl Gather<'_> {
    /// The samples of each volume, from the light the faces have.
    pub(super) fn volumes(
        &self,
        volumes: &[AmbientVolume],
        (from, stays): ((&[Vec3], &Solved, &[Circuit]), &Stays),
        numbers: &mut Numbers,
    ) -> Vec<Vec<(Vec3, ModelAmbient)>> {
        let all = volumes.iter().enumerate();
        let all = all.flat_map(|(n, volume)| places(volume).into_iter().map(move |p| (n, p)));
        let all: Vec<(usize, Vec3)> = all.collect();
        let lit = self.crew.each(&all, |&(_, place)| {
            let stays = stays.sample(place).is_some();
            (!stays).then(|| self.ambient(place, from)).flatten()
        });
        let mut samples = vec![Vec::new(); volumes.len()];
        for ((n, place), lit) in all.into_iter().zip(lit) {
            let lit = lit.map(|(cube, layers)| ModelAmbient {
                cube,
                styles: layers::of_cube(&layers, numbers),
                ..Default::default()
            });
            let light = lit.or_else(|| stays.sample(place).cloned());
            samples[n].extend(light.map(|light| (place, light)));
        }
        samples
    }
}

/// A grid across the volume, each point in the middle of its cell.
fn places(volume: &AmbientVolume) -> Vec<Vec3> {
    let size = volume.max - volume.min;
    let cells = |length: f32| (length / APART).ceil().max(1.) as usize;
    let (across, along) = (cells(size.x), cells(size.y));
    let heights = HEIGHTS.map(|h| volume.min.z + h.min(size.z / 2.));
    let at =
        |i: usize, of: usize, from: f32, length: f32| from + length * (i as f32 + 0.5) / of as f32;
    let mut all = Vec::new();
    for z in heights {
        for j in 0..along {
            for i in 0..across {
                let x = at(i, across, volume.min.x, size.x);
                all.push(Vec3::new(x, at(j, along, volume.min.y, size.y), z));
            }
        }
    }
    all.dedup();
    all
}
