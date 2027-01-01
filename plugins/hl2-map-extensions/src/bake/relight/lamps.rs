//! What added lamps alone bring to the map's faces, for a light that stands in for the finished
//! one: from one point of each texel, and steady ones only.

use super::super::{Gather, shine};
use super::{Face, Patch, SHOWS, faces};
use crate::bake::lights::Light;
use crate::bake::page::Texel;
use glam::Vec2;
use modkit_core::World;

/// The faces that an added lamp shines on, with its light.
pub(in crate::bake) fn lamps(world: &World, gather: &Gather) -> Vec<Patch> {
    if !gather.lights.iter().any(|light| light.added) {
        return Vec::new();
    }
    let faces = faces(world);
    let lights = gather.crew.each(&faces, |face| {
        let place = face.extent();
        let mut lights = gather.lights_at(&place);
        lights.retain(|l| l.added && !face.compiled && !gather.hidden(l, &place));
        lights
    });
    let lit = faces.iter().zip(&lights).filter(|(_, l)| !l.is_empty());
    let lit: Vec<(&Face, &Vec<&Light>)> = lit.collect();
    let texels: Vec<(usize, usize)> = (lit.iter().enumerate())
        .flat_map(|(f, (face, _))| face.numbers().map(move |n| (f, n as usize)))
        .collect();
    let more = gather.crew.each(&texels, |&(f, n)| more(gather, lit[f], n));
    let mut more = &more[..];
    let mut patches = Vec::new();
    for (face, _) in lit {
        let (own, others) = more.split_at(face.numbers().len());
        more = others;
        let light = own.iter().enumerate().map(|(n, more)| {
            let old = face.light(world, n);
            std::array::from_fn(|k| old[k] + more[k])
        });
        if own.iter().any(|more| more[0].max_element() > SHOWS.1) {
            let mut patch = Patch::of(face, light.collect());
            patch.switch(face, None);
            patches.push(patch);
        }
    }
    patches
}

fn more(gather: &Gather, (face, lights): (&Face, &Vec<&Light>), n: usize) -> Texel {
    let mut sum = Texel::default();
    let (point, normals) = (face.point(n, Vec2::ZERO), face.middle(n).1);
    if gather.scene.buried(point) {
        return sum;
    }
    for light in lights {
        let (light, _) = shine(light, &gather.scene, &[point], &normals);
        sum.iter_mut().zip(light).for_each(|(sum, l)| *sum += l);
    }
    sum
}
