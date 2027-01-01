//! Which faces of the map are lit again, and which keep what the last bake of the file gave them
//! (`again`).

use super::super::Gather;
use super::super::again::{Candidate, FaceSum, Known, Record, Runs, Shown, Since, Stays, Trail};
use super::super::doors::{Numbers, Solved};
use super::super::keep::Faces;
use super::super::layers::{Key, Layer};
use super::super::lights::Light;
use super::super::page::Texel;
use super::super::props::Props;
use super::super::scene::{Changed, Scene, Shape};
use super::super::things::Things;
use super::{Before, Causes, Face, Now, Patch, Relight, SHOWS, Was, faces};
use crate::geometry::Aabb;
use glam::Vec3;
use modkit_core::World;
use std::collections::BTreeMap;

/// What a face is, as a sum, and what it keeps of the last bake, with the texels that a changed
/// lamp shines on, if any. `None`: it is lit anew.
struct Kept<'a> {
    sum: FaceSum,
    stays: Option<(Stays<'a>, Option<Vec<bool>>)>,
}

/// The map's faces whose light is no longer what it was `before`, and what the next bake can
/// tell by which of them that still holds for. What does of the `last` one is not lit again.
/// `things`: those of the world now.
pub(in super::super) fn changed(
    world: &World,
    (before, props): (&Before, &Props),
    (gather, things, last): (&Gather, &Things, Option<&Faces>),
    (plain, solved, numbers): (&[Vec3], &Solved, &mut Numbers),
) -> (Vec<Patch>, Record) {
    let was = Was::new(world, before, props);
    let relight = Relight::new((world, before), was, gather, (plain, solved));
    let faces = faces(world);
    let lights = gather.lights.iter().chain(&gather.switched).cloned();
    let was = relight.before.scene.things(things.rest);
    let mut record = Record::new(
        (things.with(&was, &relight.changed), lights.collect()),
        Shown::new((world, &gather.scene), gather.slots, (plain, solved)),
        relight.changed_doors(),
    );
    let since = last.and_then(|last| {
        let places = gather.slots.iter();
        let places = places.map(|s| s.extent(&world.surfaces[s.surface]).face);
        Since::new(
            (&last.record, &last.old),
            &mut record,
            (&places.collect::<Vec<_>>(), gather.scene.skybox()),
        )
    });
    let kept = relight.kept(&faces, since.as_ref(), numbers);
    let trails: Vec<Trail> = faces.iter().map(|_| Trail::default()).collect();
    let (mut patches, texels) = relight.light(&faces, &kept, &trails);
    let whole = kept.iter().zip(&trails);
    let whole = whole.map(|(kept, trail)| kept.stays.is_none().then_some(trail));
    let whole: Vec<_> = whole.collect();
    relight.switch((&faces, &whole), &mut patches, numbers);
    if let Some(since) = &since {
        keep_patches((&faces, &kept, &texels), &mut patches, |style| {
            let key = since.key(style);
            key.map_or(style, |key| numbers.style(key))
        });
    }
    #[cfg(test)]
    gather.count_anew(1, kept.iter().filter(|kept| kept.stays.is_none()).count());
    let places: BTreeMap<usize, u32> = patches.keys().copied().zip(0..).collect();
    let known = kept.iter().zip(&trails).zip(texels).enumerate();
    let known = known.map(|(f, ((kept, trail), texels))| {
        let before = kept.stays.as_ref().map(|(stays, _)| stays.known);
        Known::new((kept.sum, before), (trail, texels), places.get(&f).copied())
    });
    let record = record.with(known.collect(), numbers.all());
    (patches.into_values().collect(), record)
}

/// Has the faces that stay keep their patches, with all but the texels that were lit again. `style`
/// gives the number that a style of the last bake has now.
fn keep_patches(
    (faces, kept, texels): (&[Face], &[Kept], &[Option<Runs>]),
    patches: &mut BTreeMap<usize, Patch>,
    mut style: impl FnMut(u16) -> u16,
) {
    for (f, (kept, texels)) in kept.iter().zip(texels).enumerate() {
        let had = kept.stays.as_ref().and_then(|(stays, _)| stays.patch);
        let Some(had) = had.filter(|_| texels.is_none() || patches.contains_key(&f)) else {
            continue;
        };
        let patch = patches.entry(f);
        let patch = patch.or_insert_with(|| Patch::of(&faces[f], had.light.0.clone()));
        patch.keep_layers(had, &mut style);
        // With none of the lamp's light left on it, it may be what the map has again.
        let lit = |texels: &Runs| texels.iter().any(|(state, _)| *state == LIT);
        let bare = texels.as_ref().is_some_and(|texels| !lit(texels));
        if bare && patch.switched_as(&faces[f]) {
            patches.remove(&f);
        }
    }
}

impl<'a> Was<'a> {
    pub(in super::super) fn new(world: &'a World, before: &Before, props: &Props) -> Self {
        let entities = before.count.1;
        // Where only props went, the map's faces and brushes are what they were.
        let shape = match before.brushes.is_empty() {
            true => Shape {
                entities: &world.entities[..entities],
                gone: &before.removed,
                standing: before.standing.clone(),
                ..Shape::of(world)
            },
            false => Shape {
                brushes: &before.brushes,
                materials: &before.materials,
                surfaces: &before.surfaces,
                entities: &world.entities[..entities],
                gone: &before.removed,
                standing: before.standing.clone(),
                ..Shape::of(world)
            },
        };
        let gone = before.removed(world).into_iter();
        let left = gone.flat_map(|prop| props.boxes(prop));
        let brushes = (shape.brushes, shape.materials);
        Self {
            changed: Changed::new(world, brushes, (&world.entities[entities..], left)),
            scene: Scene::new(world, (&shape, props), &[]),
        }
    }
}

impl<'a> Relight<'a> {
    pub(super) fn new(
        (world, before): (&'a World, &Before),
        was: Was<'a>,
        gather: &'a Gather<'a>,
        (plain, solved): (&'a [Vec3], &'a Solved),
    ) -> Self {
        let Was { scene, changed } = was;
        let lamps = gather.lights.iter().filter(|l| l.added);
        let lamps = lamps.map(|l| Aabb {
            min: l.origin,
            max: l.origin,
        });
        let dimmed = before.dim.min(Vec3::ONE);
        Self {
            places: changed.boxes.iter().copied().chain(lamps).collect(),
            faint: SHOWS.1 * dimmed.element_sum() / 3.,
            world,
            gather,
            before: gather.before(scene),
            changed,
            plain,
            solved,
        }
    }

    /// What each face keeps of the bake before.
    fn kept<'k>(
        &self,
        faces: &[Face],
        since: Option<&'k Since<'k>>,
        numbers: &Numbers,
    ) -> Vec<Kept<'k>> {
        let keys = numbers.all().into_iter().map(|(key, style)| (style, key));
        let keys: BTreeMap<u16, Key> = keys.collect();
        let steady = |layer: &Layer| keys.get(&layer.style).is_some_and(|key| key.of == 0);
        let passed = |face: &Face| face.layers.iter().any(steady);
        let mut all = self.gather.crew.each(faces, |face| {
            let (place, sum) = (&face.extent(), face.sum(self.world, &keys));
            let stays = since.and_then(|since| {
                let mut lights = self.gather.lights_at(place);
                lights.extend(self.gather.switched_at(place));
                let mut stays = since.stays(&Candidate {
                    sum: sum.whole,
                    place,
                    lights: &lights,
                    passed: passed(face),
                })?;
                let hidden = |light: &&Light| self.gather.hidden(light, place);
                stays.lamps.retain(|light| !hidden(light));
                Some((stays, None))
            });
            Kept { sum, stays }
        });
        let lamps = |f: usize| Some(&all.get(f)?.stays.as_ref()?.0.lamps);
        let texels = (0..faces.len()).filter(|f| lamps(*f).is_some_and(|l| !l.is_empty()));
        let texels = texels.flat_map(|f| faces[f].numbers().map(move |n| (f, n as usize)));
        let texels: Vec<(usize, usize)> = texels.collect();
        let lit = self.gather.crew.each(&texels, |&(f, n)| {
            self.shone((&faces[f], n), lamps(f).expect("kept"))
        });
        let mut lit = &lit[..];
        for part in texels.chunk_by(|a, b| a.0 == b.0) {
            let (own, others) = lit.split_at(part.len());
            lit = others;
            let f = part[0].0;
            let kept = &mut all[f].stays;
            let passed = kept.as_ref().is_some_and(|(stays, _)| stays.passed);
            if own.contains(&Shone::Otherwise) || passed && own.contains(&Shone::Plain) {
                *kept = None;
            } else if let Some((_, lit)) = kept.as_mut().filter(|_| own.contains(&Shone::Plain)) {
                *lit = Some(own.iter().map(|own| *own == Shone::Plain).collect());
            }
        }
        all
    }

    /// What of these lamps comes to a texel, were the others what they are.
    fn shone(&self, (face, n): (&Face, usize), lamps: &[&Light]) -> Shone {
        let (_, normals) = &face.middle(n);
        let points = self.gather.open(|by| face.point(n, by));
        let mut shone = Shone::Not;
        for light in lamps.iter().filter(|_| !points.is_empty()) {
            let (shut, through) = self.straight(light, &points, normals);
            if !through.is_empty() || light.style != 0 && shut != Texel::default() {
                return Shone::Otherwise;
            }
            if shut != Texel::default() {
                shone = Shone::Plain;
            }
        }
        shone
    }

    /// Lights the faces that keep nothing, and of the others the texels that changed lamps shine
    /// on. Gives their patches, and what became of the texels of each face it looked at.
    fn light(
        &self,
        faces: &[Face],
        kept: &[Kept],
        trails: &[Trail],
    ) -> (BTreeMap<usize, Patch>, Vec<Option<Runs>>) {
        let all: Vec<_> = faces.iter().zip(kept).zip(trails).collect();
        let causes = self.gather.crew.each(&all, |((face, kept), trail)| {
            let whole = kept.stays.as_ref().is_some_and(|(_, lit)| lit.is_none());
            let causes = (!whole && !face.compiled).then(|| self.causes(face, trail));
            causes.filter(|causes| kept.stays.is_some() || causes.any())
        });
        let lit = |f: usize| kept[f].stays.as_ref().and_then(|(_, lit)| lit.as_ref());
        let texels: Vec<(u32, u32)> = (0..faces.len())
            .filter(|f| causes[*f].is_some())
            .flat_map(|f| {
                let own = faces[f].numbers();
                let own = own.filter(move |n| lit(f).is_none_or(|lit| lit[*n as usize]));
                own.map(move |n| (f as u32, n))
            })
            .collect();
        let now = self.gather.crew.each(&texels, |&(f, n)| {
            let f = f as usize;
            let causes: &Causes = causes[f].as_ref().expect("looked for");
            self.texel((&faces[f], causes), n as usize)
        });
        let mut states = vec![None; faces.len()];
        let mut now = now.into_iter();
        let mut patches = BTreeMap::new();
        for part in texels.chunk_by(|a, b| a.0 == b.0) {
            let f = part[0].0 as usize;
            let mut all = match &kept[f].stays {
                Some((stays, _)) => before(stays, faces[f].numbers().len()),
                None => vec![Now::Same; faces[f].numbers().len()],
            };
            let own = part.iter().zip(now.by_ref());
            own.for_each(|((_, n), now)| all[*n as usize] = now);
            states[f] = Some(runs(&all));
            let had = kept[f].stays.as_ref().and_then(|(stays, _)| stays.patch);
            let switched = had.is_some_and(|had| !had.layers.is_empty());
            if switched || all.iter().any(|now| matches!(now, Now::Lit(_))) {
                patches.insert(f, self.patch(&faces[f], &all));
            }
        }
        (patches, states)
    }
}

/// What comes to a texel of lamps that are others now.
#[derive(Clone, Copy, PartialEq)]
enum Shone {
    Not,
    Plain,
    /// Of a circuit, or through a door: it is in the layers.
    Otherwise,
}

/// What became of a texel, for `Runs`.
const SAME: u8 = 0;
const BURIED: u8 = 1;
const LIT: u8 = 2;

/// What became of a face's texels in the last bake.
fn before(stays: &Stays, count: usize) -> Vec<Now> {
    let states = stays.known.texels.iter();
    let states = states.flat_map(|(state, count)| std::iter::repeat_n(*state, *count as usize));
    let all = states
        .enumerate()
        .map(|(n, state)| match (state, stays.patch) {
            (BURIED, _) => Now::Buried,
            (LIT, Some(patch)) => Now::Lit(patch.light.0[n]),
            _ => Now::Same,
        });
    let mut all: Vec<Now> = all.collect();
    all.resize(count, Now::Same);
    all
}

/// The same in a few numbers, for `Known`.
fn runs(all: &[Now]) -> Runs {
    let states = all.iter().map(|now| match now {
        Now::Same => SAME,
        Now::Buried => BURIED,
        Now::Lit(_) => LIT,
    });
    let states: Vec<u8> = states.collect();
    let runs = states.chunk_by(|a, b| a == b);
    let runs: Vec<_> = runs.map(|run| (run[0], run.len() as u32)).collect();
    match &runs[..] {
        [(SAME, _)] => Vec::new(),
        _ => runs,
    }
}
