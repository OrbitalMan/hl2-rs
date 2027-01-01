//! The light that is kept: in memory the last few bakes, whichever were used last, and the one of
//! each map file and style on disk (`store`).

use super::again::Record;
use super::doors::{Numbers, Open, Solved};
use super::layers::{Circuit, Key, Layer};
use super::looks::Looks;
use super::packed::{Packed, Texels, fields};
use super::relight::Patch;
use super::store::{Name, Store};
use super::supply::Place;
use glam::Vec3;
use modkit_core::world_extension::ModelAmbient;
use modkit_core::{Entity, World};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// How many bakes of a kind are kept in memory: a map's files and a style, before and after an
/// edit, and another style.
const KEPT: usize = 6;

/// The light of six sides, by the number of what has it.
pub(super) type Cubes = Vec<(usize, [Vec3; 6])>;

/// The light of the new faces, of the map's own that changed and of the map's samples.
#[derive(Default)]
pub(crate) struct Faces {
    pub(super) new: Texels,
    /// All light of each new face by style, for those with some that is switched.
    pub(super) layers: Vec<Vec<Layer>>,
    pub(super) old: Vec<Patch>,
    /// What the map's own samples get of the lamps of a style.
    pub(super) samples: Cubes,
    /// The styles given to layers that had none.
    pub(super) numbers: Vec<(Key, u16)>,
    /// The pairs of doors that let too little through to see.
    pub(super) faint: Vec<Open>,
    /// What models are lit by (`Handing`), packed: most of it is nothing.
    pub(super) handing: Vec<u8>,
    /// What the next bake of the same file can tell by what it need not light again.
    pub(super) record: Record,
}
fields!(Faces {
    new,
    layers,
    old,
    samples,
    numbers,
    faint,
    handing,
    record
});

/// The light of models and of rooms' samples.
#[derive(Default)]
pub(crate) struct Models {
    /// Relative to the first entity of this file.
    pub(super) own: Vec<(usize, ModelAmbient)>,
    /// What models that were there get of the lamps of a style.
    pub(super) more: Cubes,
    /// The samples of the ambient volumes added since, in their order.
    pub(super) volumes: Vec<Vec<(Vec3, ModelAmbient)>>,
    /// As in `Faces`, with those.
    pub(super) numbers: Vec<(Key, u16)>,
}
fields!(Models {
    own,
    more,
    volumes,
    numbers
});

/// The settled light of the new faces.
#[derive(Default)]
pub(super) struct Handing {
    pub(super) plain: Vec<Vec3>,
    pub(super) solved: Solved,
    pub(super) bounced: Vec<Circuit>,
}
fields!(Handing {
    plain,
    solved,
    bounced
});

impl Faces {
    #[cfg(test)]
    pub(super) fn dark(texels: usize, faces: usize) -> Self {
        Self {
            new: Texels(vec![Default::default(); texels]),
            layers: vec![Vec::new(); faces],
            ..Self::default()
        }
    }

    /// Whether it is for this many new faces and texels.
    fn fits(&self, (faces, texels): (usize, usize)) -> bool {
        self.layers.len() == faces && self.new.0.len() == texels
    }

    /// Adds what the lamps of a style bring to the map's samples.
    fn add_samples(&self, world: &mut World) {
        if let Some(lighting) = world.lighting.as_mut().filter(|_| !self.samples.is_empty()) {
            let all = &mut Arc::make_mut(lighting).ambient;
            for (i, more) in &self.samples {
                add(&mut all[*i].cube, more);
            }
        }
    }
}

fn add(cube: &mut [Vec3; 6], more: &[Vec3; 6]) {
    cube.iter_mut()
        .zip(more)
        .for_each(|(face, more)| *face += *more);
}

impl Models {
    fn add(&self, world: &mut World, (entities, volumes): (usize, usize)) {
        let own = self.own.iter();
        let own = own.map(|(i, light)| (entities + i, light.clone()));
        world.model_ambient.extend(own);
        for (i, more) in &self.more {
            if let Some(own) = world.model_ambient.get_mut(i) {
                add(&mut own.cube, more);
            }
        }
        let added = world.ambient_volumes.iter_mut().skip(volumes);
        added
            .zip(&self.volumes)
            .for_each(|(volume, samples)| volume.samples.clone_from(samples));
    }
}

/// What one bake came to.
#[derive(Clone)]
pub(crate) struct Baked {
    pub(super) place: Place,
    pub(super) faces: Arc<Faces>,
    pub(super) models: Arc<Models>,
}

impl Baked {
    #[cfg(test)]
    pub(super) fn dark(place: Place) -> Self {
        Self {
            place,
            faces: Arc::new(Faces::dark(place.new.1, place.new.0)),
            models: Arc::default(),
        }
    }

    /// Lights what has no texels; `first`: the entities and volumes there were before.
    pub(super) fn light_models(&self, world: &mut World, first: (usize, usize)) {
        self.models.add(world, first);
        self.faces.add_samples(world);
    }

    /// The entities of the layers with light through doors, and how many pairs of doors let too
    /// little light through to see.
    pub(super) fn passages(&self, world: &World) -> (Vec<Entity>, usize) {
        let numbers = Numbers::known(world, &self.models.numbers);
        let uses = |style| self.uses(style);
        (
            numbers.passages(uses),
            numbers.faint(&self.faces.faint, uses),
        )
    }

    /// Whether anything baked carries `style`.
    fn uses(&self, style: u16) -> bool {
        let rooms = self.models.volumes.iter().flatten().map(|(_, light)| light);
        let mut cubes = self.models.own.iter().map(|(_, light)| light).chain(rooms);
        let old = self.faces.old.iter().map(Patch::layers);
        let faces = self.faces.layers.iter().map(Vec::as_slice);
        let mut faces = faces.chain(old).flatten();
        cubes.any(|light| light.styles.iter().any(|(own, _)| *own == style))
            || faces.any(|layer| layer.style == style)
    }
}

/// The last bake of a file.
pub(super) struct Past {
    pub(super) light: Baked,
    /// The entities there were, as sums, and the first that the file added.
    pub(super) entities: Vec<u64>,
    pub(super) first: usize,
}

/// The last ones used of a kind, by what they were made from.
struct Last<T, const N: usize = KEPT>(Mutex<VecDeque<(u64, Arc<T>)>>);

impl<T, const N: usize> Default for Last<T, N> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T, const N: usize> Last<T, N> {
    fn all(&self) -> MutexGuard<'_, VecDeque<(u64, Arc<T>)>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn get(&self, key: u64) -> Option<Arc<T>> {
        let all = self.all();
        let (_, light) = all.iter().find(|(own, _)| *own == key)?;
        Some(light.clone())
    }
    /// Has it be the one used last.
    fn put(&self, key: u64, light: &Arc<T>) {
        let mut all = self.all();
        all.retain(|(own, _)| *own != key);
        all.truncate(N - 1);
        all.push_front((key, light.clone()));
    }
}

/// What light is made from: for the faces, and for the models.
pub(super) type Keys = (u64, u64);

/// The light of the file of this name that is made from `keys`, for a `place`.
pub(super) struct Asked<'a> {
    pub(super) name: &'a Name,
    pub(super) keys: Keys,
    pub(super) place: Place,
}

/// What is there of it.
pub(super) struct Kept {
    pub(super) faces: Option<Arc<Faces>>,
    models: Option<Arc<Models>>,
}

/// Bakes what is not kept.
pub(super) trait Bakes {
    /// What its light is made from.
    fn keys(&self) -> Keys;
    /// A light that stands in for the finished one, from the last of the same file if that is
    /// known. It is never kept.
    fn draft(&self, place: Place, last: Option<&Past>) -> Baked;
    /// The world's entities, as sums, and the first that the file added.
    fn entities(&self) -> (Vec<u64>, usize);
    /// The faces' light and the looks that the next bake may use, after the last bake of the same
    /// file and its looks, of which some may still hold.
    fn faces(&mut self, last: (Option<&Faces>, Option<&Looks>)) -> (Faces, Option<Looks>);
    fn models(&mut self, faces: &Faces) -> Models;
}

/// The light kept between builds of maps, so that one made again from the same is not lit again.
#[derive(Default)]
pub(crate) struct Cache {
    faces: Last<Faces>,
    models: Last<Models>,
    /// The last bake of each file by its name, as a sum.
    files: Last<Past>,
    /// Its looks. They take far more room than all the rest.
    looks: Last<Looks, 2>,
    store: OnceLock<Store>,
    /// For tests of shapes: every new face is black, and nothing is solved.
    #[cfg(test)]
    pub(super) dark: bool,
    /// How many bakes of faces and of models there were.
    #[cfg(test)]
    made: [std::sync::atomic::AtomicUsize; 2],
}

impl Cache {
    #[cfg(test)]
    pub(crate) fn dark() -> Self {
        Self {
            dark: true,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn made(&self) -> [usize; 2] {
        self.made
            .each_ref()
            .map(|n| n.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Lets go of all that is in memory.
    #[cfg(test)]
    pub(crate) fn forget(&self) {
        self.faces.all().clear();
        self.models.all().clear();
        self.files.all().clear();
        self.looks.all().clear();
    }

    /// How many texels of new faces looked again in the last bake, and how many faces of the
    /// map were lit again, each with how many there are.
    #[cfg(test)]
    pub(crate) fn anew(&self) -> [(usize, usize); 2] {
        let last = self.faces.all()[0].1.clone();
        let all = [last.new.0.len(), last.record.faces.len()];
        let anew = self.looks.all()[0].1.anew;
        std::array::from_fn(|n| (anew[n], all[n]))
    }

    /// The bytes that the kept looks take.
    #[cfg(test)]
    pub(crate) fn looks_size(&self) -> usize {
        self.looks.all().iter().map(|(_, looks)| looks.size()).sum()
    }

    /// Keeps light in files of this folder too.
    pub(crate) fn keep_in(&self, folder: std::path::PathBuf) {
        self.keep_with(Store::new(folder));
    }

    pub(crate) fn keep_with(&self, store: Store) {
        // The first stays.
        let _ = self.store.set(store);
    }

    pub(crate) fn store(&self) -> Option<&Store> {
        self.store.get()
    }

    /// What is kept of the light asked for, in memory or in its file.
    pub(super) fn kept(&self, asked: &Asked) -> Kept {
        let keys = asked.keys;
        let (mut faces, mut models) = (self.faces.get(keys.0), self.models.get(keys.1));
        let store = self.store.get();
        if let Some(store) = store.filter(|_| faces.is_none() || models.is_none()) {
            let read = store.read(asked.name, keys);
            faces = faces.or(read.0.map(Arc::new));
            models = models.or(read.1.map(Arc::new));
        }
        let faces = faces.filter(|faces| faces.fits(asked.place.new));
        Kept { faces, models }
    }

    /// The last bake of a file: another needs only what changed.
    pub(super) fn last(&self, name: &Name) -> Option<Arc<Past>> {
        self.files.get(name.sum())
    }

    /// The light asked for, of what is kept of it and of bakes of the rest.
    pub(super) fn complete(&self, asked: &Asked, kept: Kept, bakes: &mut dyn Bakes) -> Baked {
        let Kept { faces, models } = kept;
        #[cfg(test)]
        for (made, known) in self.made.iter().zip([faces.is_some(), models.is_some()]) {
            made.fetch_add(usize::from(!known), std::sync::atomic::Ordering::Relaxed);
        }
        let (keys, file) = (asked.keys, asked.name.sum());
        let faces = faces.unwrap_or_else(|| {
            let last = (self.files.get(file), self.looks.get(file));
            let faces = last.0.as_ref().map(|last| &*last.light.faces);
            let (faces, looks) = bakes.faces((faces, last.1.as_deref()));
            if let Some(looks) = looks {
                self.looks.put(file, &Arc::new(looks));
            }
            Arc::new(faces)
        });
        self.faces.put(keys.0, &faces);
        let models = models.unwrap_or_else(|| Arc::new(bakes.models(&faces)));
        self.models.put(keys.1, &models);
        let baked = Baked {
            place: asked.place,
            faces,
            models,
        };
        let (entities, first) = bakes.entities();
        let past = Past {
            light: baked.clone(),
            entities,
            first,
        };
        self.files.put(file, &Arc::new(past));
        if let Some(store) = self.store.get() {
            store.keep(asked.name, keys, &baked);
        }
        baked
    }
}
