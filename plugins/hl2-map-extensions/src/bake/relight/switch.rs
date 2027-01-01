//! The switched light of the map's faces and of those of earlier files: what lamps of circuits
//! give is gathered anew where it changed; what comes through doors stays, less what came before
//! and more what comes now, like the plain light.

use super::super::again::Trail;
use super::super::cull::Extent;
use super::super::doors::{Numbers, Open, Solved};
use super::super::layers::{self, Key, Layer, Parts};
use super::super::lights::Light;
use super::super::page::{Normals, Texel};
use super::super::{Counts, Gather};
use super::{Changed, FAR, Face, Patch, REACH, Relight, switched};
use crate::circuits::FIRST_STYLE;
use crate::geometry::Aabb;
use glam::Vec3;
use std::collections::BTreeMap;

/// A face to look at again: for the light of its lamps, and for that through doors.
struct Again<'a> {
    face: usize,
    trail: &'a Trail,
    /// Those that may reach it, if any of their light is not what it was.
    lamps: Option<Vec<&'a Light>>,
    doors: Option<Doors<'a>>,
}

/// The lights that may shine on a face through a door where something changed, now and before.
struct Doors<'a> {
    now: Vec<&'a Light>,
    before: Vec<&'a Light>,
    /// A change is near enough for light off faces.
    looks: bool,
}

/// What a texel has now: of circuits' lamps, and the steady light through doors more than before.
struct Found {
    lamps: Parts,
    doors: Parts,
}

impl Relight<'_> {
    /// Has the patches carry the switched light of their faces, and adds those of faces where it
    /// is not what it was. Only faces with a place for their looks are looked at.
    pub(super) fn switch(
        &self,
        (faces, trails): (&[Face], &[Option<&Trail>]),
        patches: &mut BTreeMap<usize, Patch>,
        numbers: &mut Numbers,
    ) {
        let steady = numbers.steady();
        let near = self.changed_doors();
        let all = faces.iter().zip(trails).enumerate();
        let all: Vec<_> = all
            .filter_map(|(n, (face, t))| Some((n, face, (*t)?)))
            .collect();
        let again = self.gather.crew.each(&all, |&(n, face, trail)| {
            let place = face.extent();
            let mut lamps = self.gather.switched_at(&place);
            let hidden = |light: &Light| self.gather.hidden(light, &place);
            // One that was there may have been seen before.
            lamps.retain(|light| !light.added || !hidden(light));
            let reach = layers::reach(&lamps, &place, &self.changed);
            let doors = near.iter().any(|leaf| meets(leaf, &face.bounds))
                || !near.is_empty() && face.layers.iter().any(|l| steady.contains_key(&l.style));
            Again {
                face: n,
                trail,
                lamps: reach.then(|| {
                    lamps.retain(|light| light.added || !hidden(light));
                    lamps
                }),
                doors: doors.then(|| self.doors(&place)).flatten(),
            }
        });
        let again = again.into_iter();
        let again: Vec<Again> = again
            .filter(|a| a.lamps.is_some() || a.doors.is_some())
            .collect();
        let texels: Vec<(&Again, u32)> = (again.iter())
            .flat_map(|a| faces[a.face].numbers().map(move |n| (a, n)))
            .collect();
        let was = self.solved.without_new();
        let found = self.gather.crew.each(&texels, |&(again, n)| {
            let face = &faces[again.face];
            let had = face.layers.iter().any(|l| steady.contains_key(&l.style));
            let light = patches.get(&again.face).map(|p| p.light.0[n as usize]);
            self.found((again, face, n as usize), (had, light), &was)
        });
        let mut rest = &found[..];
        for again in &again {
            let face = &faces[again.face];
            let (own, others) = rest.split_at(face.numbers().len());
            rest = others;
            let layers = relit((face, again), own, (&steady, numbers));
            if layers::alike(&switched(&face.layers), &layers.iter().collect::<Vec<_>>()) {
                continue;
            }
            let light = || face.numbers().map(|n| face.light(self.world, n as usize));
            let patch = patches.entry(again.face);
            let patch = patch.or_insert_with(|| Patch::of(face, light().collect()));
            patch.switch(face, Some(layers));
        }
        for (n, patch) in patches {
            if patch.layers.is_empty() {
                patch.switch(&faces[*n], None);
            }
        }
    }

    /// The leaves of doors with a change near them, as far as light off faces is followed.
    pub(super) fn changed_doors(&self) -> Vec<Aabb> {
        let leaves = self.gather.scene.leaves();
        leaves
            .filter(|leaf| self.places.iter().any(|place| meets(place, leaf)))
            .collect()
    }

    /// What may change the light through doors on a face, if anything.
    fn doors(&self, place: &Extent) -> Option<Doors<'_>> {
        fn through<'a>(gather: &'a Gather, place: &Extent, changed: &Changed) -> Vec<&'a Light> {
            let mut lights = gather.lights_at(place);
            lights.retain(|light| {
                let shaft = light.shaft(place);
                gather.scene.leaf_between(&shaft)
                    && (light.added || changed.between(&shaft))
                    && !gather.hidden(light, place)
            });
            lights
        }
        let doors = Doors {
            now: through(self.gather, place, &self.changed),
            before: through(&self.before, place, &self.changed),
            looks: self.changed.within(place.bounds.expanded(REACH)),
        };
        let some = doors.looks || !doors.now.is_empty() || !doors.before.is_empty();
        some.then_some(doors)
    }

    /// The switched light of a texel, if it is not inside something solid. `had`: its face has
    /// light through doors; `light` is its plain light if that changed.
    fn found(
        &self,
        (again, face, n): (&Again, &Face, usize),
        (had, light): (bool, Option<Texel>),
        was: &Solved,
    ) -> Option<Found> {
        let points = self.gather.open(|by| face.point(n, by));
        let normals = &face.middle(n).1;
        if points.is_empty() {
            return None;
        }
        let lamps = again.lamps.as_ref();
        let lamps = lamps.map(|lamps| self.gather.switched_by(&points, normals, lamps));
        let lamps = lamps.unwrap_or_default();
        let mut doors = Parts::new();
        if let Some(lights) = &again.doors {
            let rays = ((had, lights.looks), again.trail);
            let old = face.light(self.world, n);
            let now = (self.gather, self.solved, light.unwrap_or(old));
            doors = self.through((&points, normals), (rays, &lights.now), now);
            let before = (&self.before, was, old);
            let before = self.through((&points, normals), (rays, &lights.before), before);
            for (key, light) in before {
                let less = light.map(|l| -l);
                match doors.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, sum)) => sum.iter_mut().zip(less).for_each(|(sum, l)| *sum += l),
                    None => doors.push((key, less)),
                }
            }
        }
        Some(Found { lamps, doors })
    }

    /// The light through doors along the rays that meet a change. Of a face that `had` none,
    /// only those through a leaf: what its neighbours hand on of theirs is too little to see.
    fn through(
        &self,
        (points, normals): (&[Vec3], &Normals),
        (((had, looks), trail), lights): (((bool, bool), &Trail), &[&Light]),
        (gather, solved, shut): (&Gather, &Solved, Texel),
    ) -> Parts {
        if !had && gather.scene.leaves().next().is_none() {
            return Parts::new();
        }
        let leaf = |ray, limit| gather.scene.meets_leaf(ray, limit);
        let changed = |ray, limit: f32| self.changed.meets(ray, limit.min(FAR));
        let counts = Counts {
            lamp: &|light, ray, limit| leaf(ray, limit) && (light.added || changed(ray, limit)),
            look: &|ray| looks && changed(ray, REACH) && (had || leaf(ray, f32::INFINITY)),
            trail: Some(trail),
        };
        let lit = gather.gather_by((points, normals), lights, &counts);
        gather.through(&lit, normals, solved, &shut)
    }
}

/// Whether two places are near enough for light off faces to be followed from one to the other.
fn meets(a: &Aabb, b: &Aabb) -> bool {
    a.expanded(REACH).touches(*b)
}

/// All layers of the extensions' styles a face has now.
fn relit(
    (face, again): (&Face, &Again),
    found: &[Option<Found>],
    (steady, numbers): (&BTreeMap<u16, Open>, &mut Numbers),
) -> Vec<Layer> {
    let own = face.layers.iter().filter(|l| l.style >= FIRST_STYLE);
    let (doors, lamps): (Vec<&Layer>, Vec<_>) = own.partition(|l| steady.contains_key(&l.style));
    let mut layers: Vec<Layer> = match again.lamps.is_some() {
        true => {
            let found = found.iter().map(|f| f.as_ref().map(|f| &f.lamps));
            layers::gathered(found, face.texels, numbers)
        }
        false => lamps.into_iter().cloned().collect(),
    };
    if found.iter().flatten().all(|f| f.doors.is_empty()) {
        layers.extend(doors.into_iter().cloned());
    } else {
        let sum = |(n, found): (usize, &Option<Found>)| {
            let had = doors.iter().map(|l| {
                let (of, open) = (0, steady[&l.style]);
                (Key { of, open }, l.light[n])
            });
            let mut sum: Parts = had.collect();
            for (key, more) in &found.as_ref()?.doors {
                match sum.iter_mut().find(|(k, _)| k == key) {
                    Some((_, sum)) => sum.iter_mut().zip(more).for_each(|(sum, l)| *sum += *l),
                    None => sum.push((*key, *more)),
                }
            }
            Some(sum)
        };
        let sums: Vec<Option<Parts>> = found.iter().enumerate().map(sum).collect();
        layers.extend(layers::gathered(
            sums.iter().map(Option::as_ref),
            face.texels,
            numbers,
        ));
    }
    layers.sort_by_key(|l| l.style);
    layers
}
