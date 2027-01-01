//! The switched light of the map's faces and of those of earlier files, of lamps of circuits and
//! through doors: it stays, less what came before and more what comes now, like the plain light.
//! So it keeps what the faces of earlier files hand on.

use super::super::again::Trail;
use super::super::cull::Extent;
use super::super::doors::{Numbers, Open, Solved};
use super::super::layers::{self, Key, Layer, Parts, add_part};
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
    lamps: Option<Lamps<'a>>,
    doors: Option<Doors<'a>>,
}

/// The lamps of circuits whose light on a face is not what it was, now and before.
struct Lamps<'a> {
    now: Vec<&'a Light>,
    before: Vec<&'a Light>,
}

/// The lights that may shine on a face through a door where something changed, now and before.
struct Doors<'a> {
    now: Vec<&'a Light>,
    before: Vec<&'a Light>,
    /// A change is near enough for light off faces.
    looks: bool,
}

/// What a texel has more than before: of circuits' lamps, and of the steady light through doors.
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
            let doors = near.iter().any(|leaf| meets(leaf, &face.bounds))
                || !near.is_empty() && face.layers.iter().any(|l| steady.contains_key(&l.style));
            Again {
                face: n,
                trail,
                lamps: self.lamps(&place),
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
            let layers = relit(face, own, (&steady, numbers));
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

    /// The lamps of circuits that may shine on a face otherwise than before, if that may show.
    fn lamps(&self, place: &Extent) -> Option<Lamps<'_>> {
        fn others<'a>(gather: &'a Gather, place: &Extent, changed: &Changed) -> Vec<&'a Light> {
            let mut lamps = gather.switched_at(place);
            lamps.retain(|light| {
                (light.added || changed.between(&light.shaft(place)))
                    && !gather.hidden(light, place)
            });
            lamps
        }
        let lamps = Lamps {
            now: others(self.gather, place, &self.changed),
            before: others(&self.before, place, &self.changed),
        };
        let mut all = lamps.now.iter().chain(&lamps.before);
        all.any(|light| light.most(place.face) > layers::SHOWS)
            .then_some(lamps)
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
        let mut lamps = Parts::new();
        if let Some(Lamps { now, before }) = &again.lamps {
            lamps = self.gather.switched_by(&points, normals, now);
            less(
                &mut lamps,
                self.before.switched_by(&points, normals, before),
            );
        }
        let mut doors = Parts::new();
        if let Some(lights) = &again.doors {
            let rays = ((had, lights.looks), again.trail);
            let old = face.light(self.world, n);
            let now = (self.gather, self.solved, light.unwrap_or(old));
            doors = self.through((&points, normals), (rays, &lights.now), now);
            let before = (&self.before, was, old);
            let before = self.through((&points, normals), (rays, &lights.before), before);
            less(&mut doors, before);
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

/// Takes what came `before` off.
fn less(parts: &mut Parts, before: Parts) {
    for part in before {
        add_part(parts, part, -1.);
    }
}

/// All layers of the extensions' styles a face has now.
fn relit(
    face: &Face,
    found: &[Option<Found>],
    (steady, numbers): (&BTreeMap<u16, Open>, &mut Numbers),
) -> Vec<Layer> {
    let own = face.layers.iter().filter(|l| l.style >= FIRST_STYLE);
    let (doors, lamps): (Vec<&Layer>, Vec<_>) = own.partition(|l| steady.contains_key(&l.style));
    let keys: BTreeMap<u16, Key> = numbers.all().into_iter().map(|(k, s)| (s, k)).collect();
    let mut changed = |had: Vec<&Layer>, of: fn(&Found) -> &Parts| -> Vec<Layer> {
        if found.iter().flatten().all(|found| of(found).is_empty()) {
            return had.into_iter().cloned().collect();
        }
        let sum = |(n, found): (usize, &Option<Found>)| {
            let had = had.iter().map(|layer| {
                let (of, open) = (layer.style, Open::NO);
                let key = keys.get(&of).copied().unwrap_or(Key { of, open });
                (key, layer.light[n])
            });
            let mut sum: Parts = had.collect();
            let all = of(found.as_ref()?).iter();
            all.for_each(|part| add_part(&mut sum, *part, 1.));
            // A static prop's shadow is not all its pieces': more may be taken off than came.
            for (key, light) in &mut sum {
                light.iter_mut().for_each(|l| *l = l.max(key.least()));
            }
            Some(sum)
        };
        let sums: Vec<Option<Parts>> = found.iter().enumerate().map(sum).collect();
        layers::gathered(sums.iter().map(Option::as_ref), face.texels, numbers)
    };
    let mut layers = changed(lamps, |found| &found.lamps);
    layers.extend(changed(doors, |found| &found.doors));
    layers.sort_by_key(|l| l.style);
    layers
}

#[cfg(test)]
mod tests {
    use super::super::faces;
    use super::*;
    use modkit_core::World;

    /// Where a leaf swings out of a lamp's light it has less of it open than closed.
    #[test]
    fn light_that_is_less_with_a_door_open_stays_so() {
        let world = crate::bake::tests::compiled(1.);
        let mut face = faces(&world).remove(0);
        let mut numbers = Numbers::of(&World::default());
        let open = Key {
            of: FIRST_STYLE,
            open: Open([Some(0), None]),
        };
        let style = numbers.style(open);
        let all = |light: f32| vec![[Vec3::splat(light); 4]; face.numbers().len()];
        let layers = [(FIRST_STYLE, 0.5), (style, -0.25)];
        let layers = layers.map(|(style, light)| Layer {
            style,
            light: all(light),
        });
        face.layers = layers.to_vec();
        let shut = Key {
            of: FIRST_STYLE,
            open: Open::NO,
        };
        for (less, left) in [(0., 0.5), (0.125, 0.375), (0.75, 0.)] {
            let parts = vec![(shut, [Vec3::splat(-less); 4])];
            let lamps = if less > 0. { parts } else { Parts::new() };
            let found = || Found {
                lamps: lamps.clone(),
                doors: Parts::new(),
            };
            let found: Vec<_> = face.numbers().map(|_| Some(found())).collect();
            let layers = relit(&face, &found, (&BTreeMap::new(), &mut numbers));
            let light = |style: u16| {
                let layer = layers.iter().find(|layer| layer.style == style);
                layer.map_or(0., |layer| layer.light[0][0].x)
            };
            assert_eq!((light(FIRST_STYLE), light(style)), (left, -0.25), "{less}");
        }
    }
}
