//! One bake of what a file adds and changes, step by step. The finished light (`Bakes`) and the
//! coarse one that stands in for it (`draft`) are made of the same steps.

use super::carried::Stays;
use super::crew::Crew;
use super::doors::{New, Numbers, Solved};
use super::keep::{Baked, Bakes, Faces, Handing, Keys, Models, Past};
use super::layers::{self, Circuit, Layer, Parts};
use super::lights;
use super::looks::{KeptLooks, Looks};
use super::packed::{self, Packed};
use super::page::{Slot, Texel};
use super::props::Props;
use super::relight::{self, Before};
use super::scene::{self, Scene, Shape};
use super::supply::Place;
use super::{ByHeight, Gather, LOOKS, Lit, handed, inputs, lit_by_itself, looks, settle, uncover};
use glam::Vec3;
use modkit_core::World;
use modkit_core::world_extension::ModelAmbient;

/// A bake, whose parts may be kept already.
pub(super) struct Work<'a> {
    crew: Crew,
    pub(super) world: &'a World,
    pub(super) before: &'a Before,
    pub(super) slots: &'a [Slot],
    props: Props,
    /// What meets the light, once a part needs it.
    gather: Option<Gather<'a>>,
}

/// A texel of a new face: the number of its slot, and its place there.
pub(super) type At = (u32, u16, u16);

/// The new faces' texels before light passes between them.
pub(super) struct Gathered {
    pub(super) texels: Vec<At>,
    pub(super) lit: Vec<Lit>,
    /// The light each has of its own.
    pub(super) shines: Vec<Option<f32>>,
}

impl<'a> Work<'a> {
    pub(super) fn new(
        crew: Crew,
        world: &'a World,
        (before, slots): (&'a Before, &'a [Slot]),
        props: Props,
    ) -> Self {
        Self {
            crew,
            world,
            before,
            slots,
            props,
            gather: None,
        }
    }

    pub(super) fn props(&self) -> &Props {
        &self.props
    }

    fn gathers(&mut self) -> Gather<'a> {
        let shape = self.shape();
        self.gather
            .take()
            .unwrap_or_else(|| self.gather(&shape, LOOKS))
    }

    pub(super) fn shape(&self) -> Shape<'a> {
        Shape {
            standing: self.before.standing.clone(),
            ..Shape::of(self.world)
        }
    }

    /// What meets the light in the world as `shape` has it, for so many looks from a texel.
    pub(super) fn gather(&self, shape: &Shape, count: usize) -> Gather<'a> {
        let (world, added) = (self.world, self.before.count.1);
        let new = self.slots.iter().enumerate();
        let new: Vec<_> = new.map(|(i, s)| (i, s.surface)).collect();
        let (lights, sky) = lights::all(world, added);
        let scene = Scene::new(world, (shape, &self.props), &new);
        let gives = self.slots.iter().flat_map(|slot| {
            let gives = scene.reflects(&world.surfaces[slot.surface].material);
            std::iter::repeat_n(gives, slot.texels())
        });
        Gather {
            crew: self.crew.clone(),
            gives: gives.collect(),
            scene,
            slots: self.slots,
            lights,
            switched: lights::switched(world, added),
            sky,
            looks: looks(count),
            sheet: None,
            #[cfg(test)]
            anew: Default::default(),
        }
    }

    /// What comes to each texel of the new faces but from one another, with the looks `kept`.
    pub(super) fn gathered(&self, gather: &Gather, kept: Option<&KeptLooks>) -> Gathered {
        self.gathered_but(gather, kept, &|_, _| None)
    }

    /// The same but for the texels that are `given`, by their face and their number on it.
    pub(super) fn gathered_but(
        &self,
        gather: &Gather,
        kept: Option<&KeptLooks>,
        given: &(dyn Fn(usize, usize) -> Option<Lit> + Sync),
    ) -> Gathered {
        let (world, slots) = (self.world, self.slots);
        let texels: Vec<At> = (slots.iter().enumerate())
            .flat_map(|(n, slot)| {
                let (w, h) = slot.luxels;
                (0..h).flat_map(move |j| (0..w).map(move |i| (n as u32, i as u16, j as u16)))
            })
            .collect();
        let all: Vec<(usize, &Slot)> = slots.iter().enumerate().collect();
        let lights = gather.crew.each(&all, |&(n, slot)| {
            if given(n, 0).is_some() {
                return Default::default();
            }
            let place = slot.extent(&world.surfaces[slot.surface]);
            let mut lights = (gather.lights_at(&place), gather.switched_at(&place));
            lights.0.retain(|l| !gather.hidden(l, &place));
            lights.1.retain(|l| !gather.hidden(l, &place));
            lights
        });
        let lit = gather.crew.each(&texels, |&(n, i, j)| {
            let (n, at) = (n as usize, (usize::from(i), usize::from(j)));
            let given = given(n, at.1 * slots[n].luxels.0 + at.0);
            given.unwrap_or_else(|| gather.texel((n, at), &lights[n], kept))
        });
        let shines: Vec<Option<f32>> = (slots.iter())
            .map(|slot| scene::shines(&world.surfaces[slot.surface]))
            .collect();
        Gathered {
            shines: texels.iter().map(|t| shines[t.0 as usize]).collect(),
            lit,
            texels,
        }
    }

    /// The texels' whole light, once what the new faces hand on is settled.
    pub(super) fn finished(
        &self,
        gather: &Gather,
        gathered: &Gathered,
        plain: &[Vec3],
    ) -> Vec<Texel> {
        let all = gathered.lit.iter().zip(&gathered.texels);
        let all = all
            .map(|(texel, &(n, ..))| gather.finish(texel, &self.slots[n as usize].normals, plain));
        all.collect()
    }

    /// Has no texel inside something solid show dark at its face's edge.
    pub(super) fn uncovered(&self, lit: &[Lit], light: &mut [Texel]) {
        for slot in self.slots {
            let own = slot.first..slot.first + slot.texels();
            slot.uncovered(&lit[own.clone()], &mut light[own]);
        }
    }

    /// The layers of the new faces that have any: of the plain `light` and of each texel's `parts`.
    pub(super) fn layered(
        &self,
        lit: &[Lit],
        (light, parts): (&[Texel], &[Parts]),
        numbers: &mut Numbers,
    ) -> Vec<Vec<Layer>> {
        let layers = self.slots.iter().map(|slot| {
            let own = || slot.first..slot.first + slot.texels();
            slot.layered((&lit[own()], &light[own()], &parts[own()]), numbers)
        });
        layers.collect()
    }

    /// The light of models and of rooms' samples, `from` what the faces hand on, but for what
    /// `stays`.
    pub(super) fn lit_models(
        &self,
        gather: &mut Gather,
        (from, stays): ((&[Vec3], &Solved, &[Circuit]), &Stays),
        mut numbers: Numbers,
    ) -> Models {
        let (world, before) = (self.world, self.before);
        let own = solve_models(
            &world.entities[before.count.1..],
            gather,
            (from, stays),
            &mut numbers,
        );
        let volumes = &world.ambient_volumes[before.volumes..];
        let volumes = gather.volumes(volumes, (from, stays), &mut numbers);
        let more = gather.of_lamps(before, |lamps| lamps.more(world, before, (from.1, stays)));
        Models {
            own,
            more: more.unwrap_or_default(),
            volumes,
            numbers: numbers.given(),
        }
    }
}

impl Slot {
    /// As `Work::uncovered`, for the texels of this one.
    pub(super) fn uncovered(&self, lit: &[Lit], light: &mut [Texel]) {
        let buried = |n: usize| lit[n].buried;
        uncover(light, self.luxels, buried, buried);
    }

    /// As `Work::layered`.
    pub(super) fn layered(
        &self,
        (lit, light, parts): (&[Lit], &[Texel], &[Parts]),
        numbers: &mut Numbers,
    ) -> Vec<Layer> {
        let parts = lit.iter().zip(parts);
        let parts = parts.map(|(l, parts)| (!l.buried).then_some(parts));
        let mut layers = layers::gathered(parts, self.luxels, numbers);
        if !layers.is_empty() {
            let light = light.to_vec();
            layers.insert(0, Layer { style: 0, light });
        }
        layers
    }
}

impl Gathered {
    /// What the new faces show of their light, before their colours.
    pub(super) fn shown(&self, light: &[Texel]) -> Vec<Vec3> {
        let plain = light.iter().zip(&self.shines);
        plain.map(|(t, own)| scene::shown(t[0], *own)).collect()
    }
}

impl Bakes for Work<'_> {
    fn keys(&self) -> Keys {
        let faces = inputs::faces(self.world, self.before, &self.props, self.slots);
        (faces, inputs::models(self.world, self.before, faces))
    }

    fn entities(&self) -> (Vec<u64>, usize) {
        (inputs::each_entity(self.world), self.before.count.1)
    }

    fn draft(&self, place: Place, last: Option<&Past>) -> Baked {
        let edited = self.edited(place, last);
        edited.unwrap_or_else(|| self.coarse(place))
    }

    /// The light of every texel of `slots`, in their order, and of the map's that changed.
    fn faces(&mut self, (last, seen): (Option<&Faces>, Option<&Looks>)) -> (Faces, Option<Looks>) {
        let mut gather = self.gathers();
        let (world, before, slots) = (self.world, self.before, self.slots);
        let rest = inputs::rest(world, before, gather.sky);
        let looks = Looks::new(world, (&gather.scene, slots), rest);
        let kept = seen.and_then(|last| KeptLooks::new(last, &looks, gather.scene.skybox()));
        let gathered = self.gathered(&gather, kept.as_ref());
        let Gathered {
            texels,
            lit,
            shines,
        } = &gathered;
        let plain = settle(lit, shines, &gather);
        let mut light = self.finished(&gather, &gathered, &plain);
        let new = New::of(lit, shines, gather.scene.doors());
        let solved = gather.solved_of(&new, plain, 0);
        let circuits = kept.as_ref().and_then(|kept| kept.circuits());
        let bounced = gather.circuits(&new, circuits);
        let mut through = gather.layers(lit, texels, &solved, &bounced);
        gather.apply_open_leaves(world, texels, &light, (&solved, &bounced), &mut through);
        self.uncovered(lit, &mut light);
        let mut numbers = Numbers::of(world);
        let layers = self.layered(lit, (&light, &through), &mut numbers);
        let plain = gathered.shown(&light);
        let (old, record) = relight::changed(
            world,
            (before, &self.props),
            (&gather, &looks.things, last),
            (&plain, &solved, &mut numbers),
        );
        let others = last.and_then(|last| record.lamps_since(&last.record));
        let lit = |around| others.iter().flatten().any(|lamp| lamp.hands_on(around));
        let last = last.filter(|_| others.is_some());
        let last = last.map(|last| (&last.samples, &lit as handed::Another));
        let samples = gather.of_lamps(before, |lamps| lamps.handed_to_samples(world, last));
        let looked = gathered.lit.into_iter();
        let looked = looked.map(|lit| (!lit.buried).then_some(lit.looked));
        let looks = looks.with(looked.collect(), bounced.clone());
        #[cfg(test)]
        let looks = looks.counted(&gather);
        let mut handing = Vec::new();
        let faint = solved.faint.clone();
        Handing {
            plain,
            solved,
            bounced,
        }
        .pack(&mut handing);
        self.gather = Some(gather);
        let faces = Faces {
            new: packed::Texels(light),
            layers,
            old,
            samples: samples.unwrap_or_default(),
            numbers: numbers.given(),
            faint,
            handing,
            record,
        };
        (faces, Some(looks))
    }

    fn models(&mut self, faces: &Faces) -> Models {
        let mut gather = self.gathers();
        let handing: Handing = packed::whole(&faces.handing).expect("packed by `faces`");
        let from = (&handing.plain[..], &handing.solved, &handing.bounced[..]);
        let numbers = Numbers::known(self.world, &faces.numbers);
        let models = self.lit_models(&mut gather, (from, &Stays::default()), numbers);
        self.gather = Some(gather);
        models
    }
}

fn solve_models(
    entities: &[modkit_core::Entity],
    gather: &Gather<'_>,
    (from, stays): ((&[Vec3], &Solved, &[Circuit]), &Stays),
    numbers: &mut Numbers,
) -> Vec<(usize, ModelAmbient)> {
    let all: Vec<_> = entities.iter().enumerate().collect();
    let lit = gather.crew.each(&all, |&(i, e)| {
        if !lit_by_itself(e) {
            return None;
        }
        if let Some(light) = stays.own.get(&i) {
            return Some((i, light.clone(), None));
        }
        let (light, layers) = gather.model(e, from)?;
        Some((i, light, Some(layers)))
    });
    let styled = |(i, mut light, layers): (usize, ModelAmbient, Option<_>)| {
        if let Some(layers) = layers {
            match layers {
                ByHeight::One(sides) => light.styles = layers::of_cube(&sides, numbers),
                ByHeight::Tall(heights) => layers::of_heights(&mut light, &heights, numbers),
            }
        }
        (i, light)
    };
    lit.into_iter().flatten().map(styled).collect()
}
