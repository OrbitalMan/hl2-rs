//! A coarse light that stands in for the finished one while that is being made: in a second instead
//! of ten. What is straight from the sun and the lamps is as in the finished light; what faces hand
//! on is of few looks; doors are walls. The map's own faces get only what added lamps bring.

use super::carried::Stays;
use super::doors::{New, Numbers, Solved};
use super::keep::{Baked, Faces};
use super::packed;
use super::relight;
use super::scene::Shape;
use super::settle;
use super::supply::Place;
use super::work::Work;
use std::sync::Arc;

/// Looks from each texel: a set of its own, spread as evenly as the many of the finished light.
const LOOKS: usize = 32;

impl Work<'_> {
    /// The coarse light of all that `Bakes` makes the finished one of. It is never kept.
    pub(super) fn coarse(&self, place: Place) -> Baked {
        let (world, before) = (self.world, self.before);
        let shape = Shape {
            doors: false,
            ..self.shape()
        };
        let mut gather = self.gather(&shape, LOOKS);
        let gathered = self.gathered(&gather, None);
        let plain = settle(&gathered.lit, &gathered.shines, &gather);
        let mut light = self.finished(&gather, &gathered, &plain);
        let solved = Solved::default();
        let new = New::of(&gathered.lit, &gathered.shines, 0);
        let bounced = gather.circuits(&new, None);
        let parts = gather.layers(&gathered.lit, &gathered.texels, &solved, &bounced);
        self.uncovered(&gathered.lit, &mut light);
        let mut numbers = Numbers::of(world);
        let layers = self.layered(&gathered.lit, (&light, &parts), &mut numbers);
        let plain = gathered.shown(&light);
        let old = relight::lamps(world, &gather);
        let samples = gather.of_lamps(before, |lamps| lamps.handed_to_samples(world, None));
        let from = (&plain[..], &solved, &bounced[..]);
        let models = self.lit_models(&mut gather, (from, &Stays::default()), numbers);
        let faces = Faces {
            new: packed::Texels(light),
            layers,
            old,
            samples: samples.unwrap_or_default(),
            ..Faces::default()
        };
        Baked {
            place,
            faces: Arc::new(faces),
            models: Arc::new(models),
        }
    }
}
