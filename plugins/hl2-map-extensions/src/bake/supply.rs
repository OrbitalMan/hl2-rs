//! Where the files of a map get their light as it is built, one after another: what they are
//! known to have, what is kept of an earlier bake, or a new one. It is decided here alone.

use super::crew::Crew;
use super::inputs;
use super::keep::{Asked, Baked, Cache};
use super::page::Slot;
use super::props::Props;
use super::relight::Before;
use super::store::Name;
use super::work::Work;
use modkit_core::World;
use modkit_core::world_extension::ModelShapes;
use std::collections::BTreeMap;

/// The light of a map's files, each by the sum of its name.
pub(crate) type Lights = BTreeMap<u64, Baked>;

/// What light is made for: it counts from the ends of these lists, so it lies only on a world
/// where they are as long.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Place {
    /// The new faces and their texels.
    pub(super) new: (usize, usize),
    surfaces: usize,
    entities: usize,
    volumes: usize,
}

impl Place {
    fn of(world: &World, slots: &[Slot]) -> Self {
        Self {
            new: (slots.len(), slots.iter().map(Slot::texels).sum()),
            surfaces: world.surfaces.len(),
            entities: world.entities.len(),
            volumes: world.ambient_volumes.len(),
        }
    }
}

/// What a file gets that has no light yet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Missing {
    /// The finished light, which takes as long as it does.
    #[default]
    Bake,
    /// A draft of it, unless the last bake of the file leaves little to do.
    Draft,
}

pub(crate) struct Supply<'a> {
    cache: &'a Cache,
    known: &'a Lights,
    missing: Missing,
    crew: Crew,
    /// What the files got so far.
    pub(crate) given: Lights,
    /// One of them got a draft, and so did all after it: the finished light of a file is not to
    /// be made from the draft of another.
    pub(crate) drafted: bool,
}

impl<'a> Supply<'a> {
    /// The files that are `known` to have some light get that one again, whatever they would be
    /// given by now.
    pub(crate) fn new(cache: &'a Cache, known: &'a Lights, missing: Missing) -> Self {
        Self {
            cache,
            known,
            missing,
            crew: Crew::default(),
            given: Lights::new(),
            drafted: false,
        }
    }

    /// With a crew that may be called off.
    pub(crate) fn of_crew(self, crew: Crew) -> Self {
        Self { crew, ..self }
    }

    /// The light of `slots` and of all else the file of this `name` changes.
    pub(super) fn light(
        &mut self,
        (world, models): (&World, &dyn ModelShapes),
        (before, slots): (&Before, &[Slot]),
        name: &Name,
    ) -> Baked {
        let (place, file) = (Place::of(world, slots), name.sum());
        let known = self.known.get(&file).filter(|known| known.place == place);
        let baked = known.cloned().unwrap_or_else(|| {
            #[cfg(test)]
            if self.cache.dark {
                return Baked::dark(place);
            }
            let props = Props::new(world, models);
            let mut work = Work::new(&self.crew, world, (before, slots), &props);
            if self.drafted {
                return work.draft(place);
            }
            let faces = inputs::faces(world, before, &props, slots);
            let keys = (faces, inputs::models(world, before, faces));
            let asked = Asked { name, keys, place };
            let kept = self.cache.kept(&asked);
            let long = kept.faces.is_none() && !self.cache.knows(name);
            if long && self.missing == Missing::Draft {
                self.drafted = true;
                return work.draft(place);
            }
            self.cache.complete(&asked, kept, &mut work)
        });
        self.given.insert(file, baked.clone());
        baked
    }
}
