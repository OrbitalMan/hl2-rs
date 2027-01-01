//! The map's own faces after an edit, for a draft: with the last finished light of the file, and
//! on it what the edit changes straight away (`edit`).

use super::super::again::FaceSum;
use super::super::doors::{Numbers, Solved};
use super::super::edit::{Change, Edit, Grid, Held, changes};
use super::super::keep::Faces;
use super::super::layers::{self, Key};
use super::super::lights::Light;
use super::super::page::Normals;
use super::super::scene::Then;
use super::super::{Gather, Styles};
use super::{Before, Changed, Face, Patch, Relight, SHOWS, Was, faces};
use glam::{Vec2, Vec3};
use modkit_core::World;
use std::collections::{BTreeMap, BTreeSet};

static NO_LIGHT: Solved = Solved {
    shut: Vec::new(),
    open: Vec::new(),
    faint: Vec::new(),
};

/// What is another for the light of a file.
pub(in super::super) struct Edits<'a> {
    /// Since its `last` bake, if there was one.
    pub(in super::super) since: Option<Edit<'a>>,
    /// Since there was no such file.
    whole: Edit<'a>,
    faint: f32,
}

/// `None`: what changed since the `last` bake may show anywhere. `rest`: the sum of what has no
/// place.
pub(in super::super) fn edits<'a>(
    world: &'a World,
    (before, was): (&Before, Was<'a>),
    gather: &'a Gather<'a>,
    (last, rest): (Option<&Faces>, u64),
) -> Option<Edits<'a>> {
    let relight = Relight::new((world, before), was, gather, (&[], &NO_LIGHT));
    let faint = relight.faint;
    let since = match last.map(|last| &last.record) {
        None => None,
        Some(last) => {
            let (own, was) = (gather.scene.things(rest), relight.before.scene.things(rest));
            let all = own.with(&was, &relight.changed);
            let apart = all.apart(&last.things, gather.scene.skybox())?;
            let then = (!apart.solid.is_empty()).then(|| {
                let (come, gone) = own.turned((&was, &all), &last.things);
                gather.scene.as_it_was(&come, &gone)
            });
            let solid = Changed::of(apart.solid);
            Some(Edit::new(
                gather,
                (then, solid),
                (Some(&last.lights), faint),
            ))
        }
    };
    let then = Then {
        scene: relight.before.scene,
        whole: true,
    };
    let then = (Some(then), relight.changed);
    Some(Edits {
        since,
        whole: Edit::new(gather, then, (None, faint)),
        faint,
    })
}

/// A face of the map, with what shows on a dark one.
struct On<'a> {
    face: &'a Face,
    world: &'a World,
    faint: f32,
}

impl Grid for On<'_> {
    fn size(&self) -> (usize, usize) {
        self.face.texels
    }
    fn place(&self, texel: usize, by: Vec2) -> Vec3 {
        self.face.point(texel, by)
    }
    fn normals(&self, texel: usize) -> Normals {
        self.face.middle(texel).1
    }
    fn least(&self, texel: usize) -> f32 {
        SHOWS.0 * self.face.light(self.world, texel)[0].max_element() + self.faint
    }
}

/// The faces whose light is not what the world has of them. Those that the `last` bake does not
/// know have that, and what all lamps and solids of the file change. `styles`: the numbers that
/// its layers have now.
pub(in super::super) fn edited(
    world: &World,
    (gather, edits): (&Gather, &Edits),
    (last, styles): (Option<&Faces>, &Styles),
    numbers: &mut Numbers,
) -> Vec<Patch> {
    let faces = faces(world);
    let keys = numbers.all().into_iter().map(|(key, style)| (style, key));
    let keys: BTreeMap<u16, Key> = keys.collect();
    let known = last.zip(edits.since.as_ref()).map(|(last, since)| {
        let faces = [|sum: &FaceSum| sum.whole, |sum: &FaceSum| sum.plain];
        (last, since, faces.map(|sum| last.record.map_faces(sum)))
    });
    let added = gather.switched.iter().filter(|light| light.added);
    let added: BTreeSet<u16> = added.map(|light| light.style).collect();
    // What of a face's layers comes of the file: of its lamps, and through doors.
    let of_file = |key: &Key| key.of == 0 || added.contains(&key.of);
    let own = |style: &u16| added.contains(style) || keys.get(style).is_some_and(of_file);
    let had = gather.crew.each(&faces, |face| {
        let found = known.as_ref().and_then(|(last, since, [whole, plain])| {
            let sum = face.sum(world, &keys);
            let same = whole.get(&sum.whole).map(|patch| (patch, true));
            let (patch, same) = same.or_else(|| Some((plain.get(&sum.plain)?, false)))?;
            Some((patch.map(|n| &last.old[n]), same, *since))
        });
        let (patch, same, edit) = found.unwrap_or((None, true, &edits.whole));
        // Of the lamps of earlier files it has in the world what it has.
        let count = |light: &Light| light.added;
        let reached = (!face.compiled).then(|| edit.reached(&face.extent(), count));
        ((patch, same), reached.flatten())
    });
    let (patches, reached): (Vec<(Option<&Patch>, bool)>, Vec<_>) = had.into_iter().unzip();
    let on = |face| On {
        face,
        world,
        faint: edits.faint,
    };
    let mut changes = changes(&faces.iter().map(on).collect::<Vec<_>>(), &reached, gather);
    for ((had, same), changes) in patches.iter().zip(&mut changes) {
        // The layers it takes from the world have what the edit changes of them.
        let count = |key: &Key| *same || added.contains(&key.of) || had.is_some() && key.of == 0;
        changes.iter_mut().for_each(|change| change.only(count));
    }
    let all = faces.iter().zip(patches).zip(&changes);
    let all = all.filter_map(|((face, (had, same)), changes)| {
        if had.is_none() && changes.is_empty() {
            return None;
        }
        let mut patch = match had {
            Some(had) => face.again(had, styles),
            None => face.as_it_is(world),
        };
        if had.is_some() && !same {
            // Only its switched light is another.
            patch.take_layers(face, own);
        }
        let changed = patch.take((changes, edits.faint), numbers);
        (had.is_some() || changed).then_some(patch)
    });
    all.collect()
}

impl Face {
    /// With the light of the patch it had.
    fn again(&self, had: &Patch, styles: &Styles) -> Patch {
        let mut patch = Patch::of(self, had.light.0.clone());
        patch.keep_layers(had, |style| styles.now(style));
        patch
    }

    /// With the light it has in the world.
    fn as_it_is(&self, world: &World) -> Patch {
        let light = self.numbers().map(|n| self.light(world, n as usize));
        let mut patch = Patch::of(self, light.collect());
        patch.switch(self, None);
        patch
    }
}

impl Patch {
    /// Has the layers that its face has, but for those that are its `own`.
    fn take_layers(&mut self, face: &Face, own: impl Fn(&u16) -> bool) {
        self.layers.retain(|layer| own(&layer.style));
        let others = face
            .layers
            .iter()
            .filter(|l| l.style != 0 && !own(&l.style));
        self.layers.extend(others.cloned());
        layers::begin_with(&mut self.layers, &self.light.0);
    }

    /// Takes the changes of its texels, if any is more than `faint`; whether one was.
    fn take(&mut self, (changes, faint): (&[Change], f32), numbers: &mut Numbers) -> bool {
        let mut held = Held {
            plain: std::mem::take(&mut self.light.0),
            layers: std::mem::take(&mut self.layers),
        };
        let shows = held.shows(changes, faint);
        if shows {
            held.take(changes, (self.texels, false), numbers);
        }
        (self.light.0, self.layers) = (held.plain, held.layers);
        shows
    }
}
