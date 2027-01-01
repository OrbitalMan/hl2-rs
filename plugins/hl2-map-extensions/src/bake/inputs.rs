//! What a bake reads of a world, as one number: the same number gives the same light. A file's
//! text is no part of it, so that what changes no light, such as where a person looks, keeps the
//! light, and a change of the plugin that builds other walls of the same text does not.
//!
//! **Whatever a bake comes to read has to be added here**, and a change of how it lights raises
//! `VERSION`.

use super::doors::Numbers;
use super::page::Slot;
use super::props::Props;
use super::relight::Before;
use super::{in_parallel, lit_by_itself, scene};
use crate::circuits;
use glam::{Vec2, Vec3};
use hl2_map_edit::sky;
use modkit_core::{Brush, Entity, StyleSamples, StyledLightmap, Surface, World, look};
use std::hash::{Hash, Hasher};

/// The version of the bake. Light of another one is baked again.
pub(super) const VERSION: u32 = 7;

/// A sum over words that is the same on every computer and with every compiler.
#[derive(Clone)]
pub(super) struct Sum(u64);

impl Default for Sum {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for Sum {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        words
            .iter()
            .for_each(|word| self.write_u64(u64::from_le_bytes(*word)));
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.write_u64(u64::from_le_bytes(last));
        }
    }
    fn write_u64(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(23) ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    fn write_u8(&mut self, word: u8) {
        self.write_u64(word.into());
    }
    fn write_u16(&mut self, word: u16) {
        self.write_u64(word.into());
    }
    fn write_u32(&mut self, word: u32) {
        self.write_u64(word.into());
    }
    fn write_usize(&mut self, word: usize) {
        self.write_u64(word as u64);
    }
    fn finish(&self) -> u64 {
        let all = (self.0 ^ (self.0 >> 32)).wrapping_mul(0xd6e8_feb8_6659_fd93);
        all ^ (all >> 32)
    }
}

impl Sum {
    pub(super) fn of(add: impl FnOnce(&mut Self)) -> u64 {
        let mut sum = Self::default();
        add(&mut sum);
        sum.finish()
    }
    fn two(&mut self, [a, b]: [f32; 2]) {
        self.write_u64(u64::from(a.to_bits()) << 32 | u64::from(b.to_bits()));
    }
    pub(super) fn place(&mut self, p: Vec3) {
        self.two([p.x, p.y]);
        self.write_u32(p.z.to_bits());
    }
    pub(super) fn flat(&mut self, p: Vec2) {
        self.two(p.to_array());
    }
    pub(super) fn halves(&mut self, values: &[u16]) {
        self.write_usize(values.len());
        let (words, rest) = values.as_chunks::<4>();
        for [a, b, c, d] in words {
            let word = [*a, *b, *c, *d].map(u64::from);
            self.write_u64(word[0] | word[1] << 16 | word[2] << 32 | word[3] << 48);
        }
        rest.iter().for_each(|value| self.write_u16(*value));
    }
    /// What of a material gives, hands on or lets through light: not its gloss.
    fn material(&mut self, name: &str) {
        look::base(name).to_ascii_lowercase().hash(self);
        let look = look::of(name).unwrap_or_default();
        let [opacity, glow] = [look.opacity, look.glow].map(|v| v.map(f32::to_bits));
        (look.tint, opacity, glow).hash(self);
        (sky::is_sky(name), hl2_map_edit::brush::is_shown(name)).hash(self);
    }
    fn brush(&mut self, brush: &Brush) {
        self.write_u32(brush.contents);
        self.write_usize(brush.planes.len());
        for plane in &brush.planes {
            self.place(plane.normal);
            self.write_u32(plane.distance.to_bits());
        }
    }
    pub(super) fn surface(&mut self, surface: &Surface) {
        self.material(&surface.material);
        (surface.background, surface.lightmap, &surface.indices).hash(self);
        self.write_usize(surface.vertices.len());
        for v in &surface.vertices {
            self.place(v.position);
            self.place(v.normal);
            self.flat(v.uv);
            self.flat(v.light_uv);
            v.skin.is_some().hash(self);
        }
    }
    fn samples(&mut self, styles: &StyleSamples) {
        for (style, light) in styles {
            (style, light.len()).hash(self);
            light
                .iter()
                .for_each(|light| self.place(Vec3::from(*light)));
        }
    }
    fn styled(&mut self, face: &StyledLightmap) {
        (face.page, face.x, face.y, face.width, face.height).hash(self);
        self.samples(&face.styles);
        face.bump_styles
            .iter()
            .flatten()
            .for_each(|s| self.samples(s));
    }
    /// The sums of many, made on all cores, in their order.
    fn all<T: Sync>(&mut self, items: &[T], add: impl Fn(&mut Self, &T) + Sync) {
        let sums = in_parallel(items, |item| Self::of(|sum| add(sum, item)));
        sums.hash(self);
    }
}

/// Whether the bake of faces reads an entity: one that shines, one that stops light, or the
/// record of a layer.
fn matters(e: &Entity) -> bool {
    circuits::is_light(e)
        || e.class() == "light_environment"
        || e.get(scene::CASTS).is_some()
        || circuits::door(e).is_some()
        || circuits::passage(e).is_some()
}

/// What the light of the faces is made from: those of `slots` and the world's own.
pub(super) fn faces(world: &World, before: &Before, props: &Props, slots: &[Slot]) -> u64 {
    Sum::of(|sum| {
        sum.write_u32(VERSION);
        for brushes in [&world.brushes, &before.brushes] {
            sum.all(brushes, Sum::brush);
        }
        for materials in [&world.brush_side_materials, &before.materials] {
            sum.all(materials, |sum, sides| {
                sides.iter().for_each(|side| sum.material(side));
            });
        }
        for surfaces in [&world.surfaces, &before.surfaces, &world.terrain] {
            sum.all(surfaces, Sum::surface);
        }
        slots.iter().for_each(|slot| slot.surface.hash(sum));
        sum.all(&world.lightmaps, |sum, page| {
            (page.width, page.height).hash(sum);
            sum.halves(&page.rgba);
            page.bump
                .iter()
                .flat_map(|b| b.iter())
                .for_each(|b| sum.halves(b));
        });
        sum.all(&world.lightmap_styles, Sum::styled);
        for (material, color) in &world.reflectivity {
            material.hash(sum);
            sum.place(*color);
        }
        recorded(world, before.style, sum);
        world.light_tint.map(|t| t.map(f32::to_bits)).hash(sum);
        if let Some(camera) = &world.background_camera {
            sum.place(camera.origin);
            sum.write_u32(camera.scale.to_bits());
        }
        props.sum(sum);
        (&world.removed_static_props, &before.removed).hash(sum);
        entities(world, before, sum);
        (&before.standing, before.style, before.count.0).hash(sum);
        sum.place(before.dim);
    })
}

/// What of it has no place of its own, for `again`: the rest are things, lamps and faces there.
pub(super) fn rest(world: &World, before: &Before, sky: Vec3) -> u64 {
    Sum::of(|sum| {
        sum.write_u32(VERSION);
        sum.place(sky);
        Numbers::sum(world, sum);
        world.light_tint.map(|t| t.map(f32::to_bits)).hash(sum);
        if let Some(camera) = &world.background_camera {
            sum.place(camera.origin);
            sum.write_u32(camera.scale.to_bits());
        }
        let far = world.surfaces.iter().filter(|s| s.background);
        far.for_each(|surface| sum.surface(surface));
        before.style.hash(sum);
        sum.place(before.dim);
        if before.style {
            samples(world, sum);
        }
    })
}

/// The lights the map's compiler recorded and, for a style, the places of its samples.
fn recorded(world: &World, style: bool, sum: &mut Sum) {
    let Some(lighting) = world.lighting.as_deref() else {
        return;
    };
    for light in &lighting.lights {
        [light.origin, light.intensity, light.normal]
            .into_iter()
            .for_each(|v| sum.place(v));
        (light.kind as i32, light.style, light.flags).hash(sum);
        sum.two([light.stopdot, light.stopdot2]);
        sum.two([light.exponent, light.radius]);
        light.attenuation.map(f32::to_bits).hash(sum);
    }
    if style {
        samples(world, sum);
    }
}

/// The places of its light samples.
fn samples(world: &World, sum: &mut Sum) {
    let Some(lighting) = world.lighting.as_deref() else {
        return;
    };
    for leaf in &lighting.leaves {
        sum.place(leaf.mins);
        sum.place(leaf.maxs);
        (leaf.ambient_first, leaf.ambient_count).hash(sum);
    }
    let places = lighting.ambient.iter().map(|sample| sample.position);
    places.for_each(|place| place.hash(sum));
}

/// The entities the faces' light comes from, with the brushes of those that are made of some.
fn entities(world: &World, before: &Before, sum: &mut Sum) {
    for (i, e) in world
        .entities
        .iter()
        .enumerate()
        .filter(|(_, e)| matters(e))
    {
        (i >= before.count.1, &e.properties).hash(sum);
        let id = e
            .get("model")
            .and_then(|m| m.strip_prefix('*')?.parse().ok());
        let model = id.and_then(|id: usize| world.brush_models.iter().find(|m| m.id == id));
        if let Some(model) = model {
            sum.place(model.mins);
            sum.place(model.maxs);
            model.brushes.iter().for_each(|brush| sum.brush(brush));
        }
    }
}

/// Each entity of the world, as a sum.
pub(super) fn each_entity(world: &World) -> Vec<u64> {
    let all = world.entities.iter();
    all.map(|e| Sum::of(|sum| e.properties.hash(sum))).collect()
}

/// What the light of models and of rooms' samples is made from: that of the `faces`, and where
/// they are.
pub(super) fn models(world: &World, before: &Before, faces: u64) -> u64 {
    Sum::of(|sum| {
        sum.write_u64(faces);
        let added = world.entities[before.count.1..].iter().enumerate();
        for (i, e) in added.filter(|(_, e)| lit_by_itself(e)) {
            (i, &e.properties).hash(sum);
        }
        for volume in &world.ambient_volumes[before.volumes..] {
            sum.place(volume.min);
            sum.place(volume.max);
        }
        if before.style {
            for i in world.model_ambient.range(..before.count.1).map(|(i, _)| i) {
                (i, &world.entities[*i].properties).hash(sum);
            }
        }
    })
}
