//! The light of models and of rooms' samples that an edit does not reach.

use super::super::cull::Extent;
use super::super::keep::Past;
use super::super::work::Work;
use super::super::{inputs, relight::Edits};
use super::Styles;
use crate::geometry::Aabb;
use glam::Vec3;
use modkit_core::world_extension::ModelAmbient;
use std::collections::{BTreeMap, HashMap};

/// How far from its origin a model may take its light.
const AROUND: f32 = 96.;

/// What stays, by the numbers of the entities and by the samples' places.
#[derive(Default)]
pub(in super::super) struct Stays {
    pub(in super::super) own: BTreeMap<usize, ModelAmbient>,
    pub(in super::super) more: BTreeMap<usize, [Vec3; 6]>,
    samples: HashMap<[u32; 3], ModelAmbient>,
}

impl Stays {
    pub(in super::super) fn sample(&self, place: Vec3) -> Option<&ModelAmbient> {
        self.samples.get(&bits(place))
    }
}

fn bits(place: Vec3) -> [u32; 3] {
    place.to_array().map(f32::to_bits)
}

impl Work<'_> {
    /// What the models have that were there in the `past`, and that no edit since reaches.
    pub(super) fn models_that_stay(&self, past: &Past, edits: &Edits, styles: &Styles) -> Stays {
        let Some(edit) = &edits.since else {
            return Stays::default();
        };
        let (world, first) = (self.world, self.before.count.1);
        let stays = |place: Vec3, around: f32| {
            let room = Aabb {
                min: place - around,
                max: place + around,
            };
            edit.reached(&Extent::new(room, None), |_| true).is_none()
        };
        let again = |light: &ModelAmbient| {
            let mut light = light.clone();
            let all = light.styles.iter_mut();
            all.for_each(|(style, _)| *style = styles.now(*style));
            light
        };
        let models = &past.light.models;
        let entity = |n: &usize| past.entities.get(*n);
        let own = models.own.iter();
        let own = own.filter_map(|(n, light)| Some((*entity(&(past.first + n))?, light)));
        let own: HashMap<u64, &ModelAmbient> = own.collect();
        let more = models.more.iter();
        let more: HashMap<u64, &[Vec3; 6]> = more
            .filter_map(|(n, light)| Some((*entity(n)?, light)))
            .collect();
        let samples = models.volumes.iter().flatten();
        let samples = samples.filter(|(place, _)| stays(*place, 1.));
        let mut all = Stays {
            samples: samples.map(|(p, light)| (bits(*p), again(light))).collect(),
            ..Stays::default()
        };
        for (n, sum) in inputs::each_entity(world).into_iter().enumerate() {
            let (own, more) = (own.get(&sum), more.get(&sum));
            if own.is_none() && more.is_none() || !stays(world.entities[n].origin(), AROUND) {
                continue;
            }
            match n.checked_sub(first) {
                Some(n) => all.own.extend(own.map(|light| (n, again(light)))),
                None => all.more.extend(more.map(|light| (n, **light))),
            }
        }
        all
    }
}
