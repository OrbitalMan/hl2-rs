//! Baked light for what an extension adds, as the map's compiler would have made it (Source SDK
//! `utils/vrad`): light straight from the sun, the sky and the lamps, shadowed by the edited
//! world, and what every lit face hands on, the map's own with the light it was compiled with.

mod again;
mod cull;
mod doors;
mod handed;
mod inputs;
mod keep;
mod layers;
mod lights;
mod looks;
mod packed;
pub(crate) mod page;
mod props;
mod relight;
mod scene;
mod store;
#[cfg(test)]
mod tests;
mod things;
mod tree;
mod volumes;

use again::Trail;
use doors::{New, Numbers, Open, Solved};
use glam::{Vec2, Vec3};
pub(crate) use keep::Cache;
use keep::{Baked, Bakes, Faces, Handing, Models};
use layers::{Circuit, Layer, Parts};
use lights::Light;
use looks::{KeptLooks, Looked, Looks};
use modkit_core::lighting::CUBE_AXES;
use modkit_core::world_extension::{ModelAmbient, ModelShapes, VerticalLight};
use modkit_core::{Surface, World};
use packed::Packed;
use page::{Normals, Slot, Texel};
use props::Props;
pub(crate) use relight::Before;
pub(crate) use scene::CASTS;
use scene::{Glow, Scene, Seen, Shape};
use std::sync::Arc;
pub(crate) use store::{Known, Name};

/// Looks from each texel into the half space before it.
const LOOKS: usize = 256;
/// Points across a texel, each way, that its shadows are averaged over.
const ACROSS: usize = 3;
/// How often light may pass between new faces, and the change below which it stops.
const BOUNCES: usize = 64;
const SETTLED: f32 = 1e-3;

/// What one texel gets.
#[derive(Default)]
struct Lit {
    /// Light that is settled: straight from the lights, the sky and the map's own faces.
    settled: Texel,
    looked: Arc<Looked>,
    /// What comes straight from lamps that can be switched, by their styles.
    switched: Parts,
    /// What comes straight from the others when doors are open.
    through: Vec<(Open, Texel)>,
    /// All of it lies inside something solid.
    buried: bool,
}

/// Bakes the unlit faces added since `before`, by the map's lights and those of the entities added
/// since, and the map's own light where the changes reach it; returns the faces to add for the
/// parts of the map's that changed, and how many pairs of doors let too little light through to
/// see. `cache` may have it already; `name` is that of the file it is kept in.
pub(crate) fn light(
    world: &mut World,
    models: &dyn ModelShapes,
    (before, cache, name): (&Before, &Cache, &Name),
) -> (Vec<Surface>, usize) {
    let unlit = |&i: &usize| {
        let surface = &world.surfaces[i];
        surface.lightmap.is_none() && hl2_map_edit::brush::is_shown(&surface.material)
    };
    let faces: Vec<usize> = (before.count.0..world.surfaces.len())
        .filter(unlit)
        .collect();
    let (slots, mut shelf) = page::lay_out(&world.surfaces, &faces);
    if slots.is_empty() && before.is_same(world) {
        lights::publish(world, before.entities());
        return (Vec::new(), 0);
    }
    let Baked { faces, models } = &baked(world, models, &slots, (before, cache, name));
    let light = Baked {
        faces: faces.clone(),
        models: models.clone(),
    };
    let (passages, faint) = light.passages(world);
    lights::publish(world, before.entities());
    light.light_models(world, (before.count.1, before.volumes));
    let old = faces.old.iter();
    let (stay, old): (Vec<_>, Vec<_>) = old.partition(|p| before.standing.contains(&p.surface));
    stay.iter().for_each(|patch| patch.stay(world));
    let places: Vec<_> = old.iter().map(|p| shelf.place(p.texels)).collect();
    let mut pages = shelf.blank();
    let base = world.lightmaps.len();
    let new = (&faces.new.0[..], &faces.layers[..]);
    let mut styled = page::write(&mut world.surfaces, &slots, new, (&mut pages, base));
    let patches = old.iter().zip(&places);
    styled.extend(patches.filter_map(|(patch, &(page, at))| patch.styled((base + page, at))));
    let patches = old.iter().zip(places);
    let moved = patches.map(|(patch, place)| patch.moved(world, place, (&mut pages, base)));
    let moved = moved.collect();
    relight::take_out(&old, &mut world.surfaces);
    world.lightmaps.extend(pages.into_iter().map(Arc::new));
    world.lightmap_styles.extend(styled);
    world.entities.extend(passages);
    (moved, faint)
}

/// The light of `slots` and of all else the file changes, kept or made now.
fn baked(
    world: &World,
    models: &dyn ModelShapes,
    slots: &[Slot],
    (before, cache, name): (&Before, &Cache, &Name),
) -> Baked {
    let size = (slots.len(), slots.iter().map(Slot::texels).sum());
    #[cfg(test)]
    if cache.dark {
        return Baked {
            faces: Arc::new(Faces::dark(size.1, size.0)),
            models: Arc::default(),
        };
    }
    let props = Props::new(world, models);
    let faces = inputs::faces(world, before, &props, slots);
    let keys = (faces, inputs::models(world, before, faces));
    let mut work = Work {
        world,
        before,
        slots,
        props: &props,
        gather: None,
    };
    cache.get(name, keys, size, &mut work)
}

/// A bake, whose parts may be kept already.
struct Work<'a> {
    world: &'a World,
    before: &'a Before,
    slots: &'a [Slot],
    props: &'a Props,
    /// What meets the light, once a part needs it.
    gather: Option<Gather<'a>>,
}

impl<'a> Work<'a> {
    fn gathers(&mut self) -> Gather<'a> {
        let (world, added) = (self.world, self.before.count.1);
        self.gather.take().unwrap_or_else(|| {
            let new = self.slots.iter().enumerate();
            let new: Vec<_> = new.map(|(i, s)| (i, s.surface)).collect();
            let (lights, sky) = lights::all(world, added);
            let scene = Scene::new(world, (&Shape::of(world), self.props), &new);
            let gives = self.slots.iter().flat_map(|slot| {
                let gives = scene.reflects(&world.surfaces[slot.surface].material);
                std::iter::repeat_n(gives, slot.texels())
            });
            Gather {
                gives: gives.collect(),
                scene,
                slots: self.slots,
                lights,
                switched: lights::switched(world, added),
                sky,
                looks: looks(),
                #[cfg(test)]
                anew: Default::default(),
            }
        })
    }
}

impl Bakes for Work<'_> {
    /// The light of every texel of `slots`, in their order, and of the map's that changed.
    fn faces(&mut self, (last, seen): (Option<&Faces>, Option<&Looks>)) -> (Faces, Looks) {
        let mut gather = self.gathers();
        let (world, before, slots) = (self.world, self.before, self.slots);
        let texels: Vec<(u32, u16, u16)> = (slots.iter().enumerate())
            .flat_map(|(n, slot)| {
                let (w, h) = slot.luxels;
                (0..h).flat_map(move |j| (0..w).map(move |i| (n as u32, i as u16, j as u16)))
            })
            .collect();
        let lights = in_parallel(slots, |slot| {
            let place = slot.extent(&world.surfaces[slot.surface]);
            let mut lights = (gather.lights_at(&place), gather.switched_at(&place));
            lights.0.retain(|l| !gather.hidden(l, &place));
            lights.1.retain(|l| !gather.hidden(l, &place));
            lights
        });
        let rest = inputs::rest(world, before, gather.sky);
        let looks = Looks::new(world, (&gather.scene, slots), rest);
        let kept = seen.and_then(|last| KeptLooks::new(last, &looks, gather.scene.skybox()));
        let lit = in_parallel(&texels, |&(n, i, j)| {
            let (n, at) = (n as usize, (usize::from(i), usize::from(j)));
            gather.texel((n, at), &lights[n], kept.as_ref())
        });
        let shines: Vec<Option<f32>> = (slots.iter())
            .map(|slot| scene::shines(&world.surfaces[slot.surface]))
            .collect();
        let shines: Vec<Option<f32>> = texels.iter().map(|t| shines[t.0 as usize]).collect();
        let plain = settle(&lit, &shines, &gather.gives);
        let mut light: Vec<Texel> = lit
            .iter()
            .zip(&texels)
            .map(|(texel, &(n, ..))| gather.finish(texel, &slots[n as usize].normals, &plain))
            .collect();
        let new = New::of(&lit, &shines, gather.scene.doors());
        let solved = gather.solved_of(&new, plain, 0);
        let circuits = kept.as_ref().and_then(|kept| kept.circuits());
        let bounced = gather.circuits(&new, circuits);
        let mut through = gather.layers(&lit, &texels, &solved, &bounced);
        gather.apply_open_leaves(world, &texels, &light, (&solved, &bounced), &mut through);
        for slot in slots {
            let buried = |n: usize| lit[slot.first + n].buried;
            let texels = &mut light[slot.first..][..slot.texels()];
            uncover(texels, slot.luxels, buried, buried);
        }
        let mut numbers = Numbers::of(world);
        let layers = slots.iter().map(|slot| {
            let own = slot.first..slot.first + slot.texels();
            let parts = lit[own.clone()].iter().zip(&through[own]);
            let parts = parts.map(|(l, through)| (!l.buried).then_some(through));
            let mut layers = layers::gathered(parts, slot.luxels, &mut numbers);
            if !layers.is_empty() {
                let light = light[slot.first..][..slot.texels()].to_vec();
                layers.insert(0, Layer { style: 0, light });
            }
            layers
        });
        let layers: Vec<_> = layers.collect();
        let plain = light.iter().zip(&shines);
        let plain: Vec<Vec3> = plain.map(|(t, own)| scene::shown(t[0], *own)).collect();
        let (old, record) = relight::changed(
            world,
            (before, self.props),
            (&gather, &looks.things, last),
            (&plain, &solved, &mut numbers),
        );
        let last = last.and_then(|last| Some((&last.samples, record.lamps_since(&last.record)?)));
        let samples = gather.of_lamps(before, |lamps| lamps.handed_to_samples(world, last));
        let looked = (lit.into_iter()).map(|lit| (!lit.buried).then_some(lit.looked));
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
        (faces, looks)
    }

    fn models(&mut self, faces: &Faces) -> Models {
        let mut gather = self.gathers();
        let (world, before) = (self.world, self.before);
        let handing: Handing = packed::whole(&faces.handing).expect("packed by `faces`");
        let from = (&handing.plain[..], &handing.solved, &handing.bounced[..]);
        let mut numbers = Numbers::known(world, &faces.numbers);
        let own = solve_models(
            &world.entities[before.count.1..],
            &gather,
            from,
            &mut numbers,
        );
        let volumes = &world.ambient_volumes[before.volumes..];
        let volumes = gather.volumes(volumes, from, &mut numbers);
        let more = gather.of_lamps(before, |lamps| lamps.more(world, before, &handing.solved));
        self.gather = Some(gather);
        Models {
            own,
            more: more.unwrap_or_default(),
            volumes,
            numbers: numbers.given(),
        }
    }
}

/// Whether the bake gives a model light of its own.
fn lit_by_itself(e: &modkit_core::Entity) -> bool {
    // Of what moves with another only a handle: it keeps the light of its closed leaf.
    matches!(
        e.class(),
        "prop_dynamic" | "prop_dynamic_override" | crate::format::MODEL_DOOR
    ) && (e.get("parentname").is_none() || e.get(crate::model_part::KEY).is_some())
        && e.get("lightingorigin").is_none()
}

fn solve_models(
    entities: &[modkit_core::Entity],
    gather: &Gather<'_>,
    from: (&[Vec3], &Solved, &[Circuit]),
    numbers: &mut Numbers,
) -> Vec<(usize, ModelAmbient)> {
    let all: Vec<_> = entities.iter().enumerate().collect();
    let lit = in_parallel(&all, |&(i, e)| {
        if !lit_by_itself(e) {
            return None;
        }
        Some((i, gather.model(e, from)?))
    });
    let styled = |(i, (mut light, layers)): (usize, (ModelAmbient, _))| {
        light.styles = layers::of_cube(&layers, numbers);
        (i, light)
    };
    lit.into_iter().flatten().map(styled).collect()
}

/// Runs `work` on every item on all cores; the results keep the items' order.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let chunk = items.len().div_ceil(cores * 128).max(1);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut parts = std::thread::scope(|scope| {
        let worker = || {
            let mut done = Vec::new();
            loop {
                let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(part) = items.chunks(chunk).nth(n) else {
                    return done;
                };
                done.push((n, part.iter().map(&work).collect::<Vec<R>>()));
            }
        };
        let workers: Vec<_> = (0..cores).map(|_| scope.spawn(worker)).collect();
        let done = workers
            .into_iter()
            .flat_map(|w| w.join().expect("a light worker"));
        done.collect::<Vec<_>>()
    });
    parts.sort_by_key(|(n, _)| *n);
    parts.into_iter().flat_map(|(_, part)| part).collect()
}

/// Evenly spread directions about +z, as many toward it as light counts there: every texel
/// looks the same ways, so that neighbours agree.
fn looks() -> Vec<Vec3> {
    let turn = std::f32::consts::PI * (3. - 5f32.sqrt());
    let look = |n: usize| {
        let out = (n as f32 + 0.5) / LOOKS as f32;
        let (sin, cos) = (n as f32 * turn).sin_cos();
        Vec3::new(out.sqrt() * cos, out.sqrt() * sin, (1. - out).sqrt())
    };
    (0..LOOKS).map(look).collect()
}

struct Gather<'a> {
    scene: Scene<'a>,
    slots: &'a [Slot],
    lights: Vec<Light>,
    /// Those that can be switched, by style; none of their light is in any other's.
    switched: Vec<Light>,
    sky: Vec3,
    looks: Vec<Vec3>,
    /// The share of its light that each texel of `slots` hands on.
    gives: Vec<Vec3>,
    /// What a bake did not keep: `Looks::anew`.
    #[cfg(test)]
    anew: [std::sync::atomic::AtomicUsize; 2],
}

impl<'a> Gather<'a> {
    /// The same in the world as it was before, without the lamps that were added.
    fn before(&self, scene: Scene<'a>) -> Self {
        let old = |lights: &[Light]| lights.iter().filter(|l| !l.added).cloned().collect();
        Self {
            scene,
            slots: self.slots,
            lights: old(&self.lights),
            switched: old(&self.switched),
            sky: self.sky,
            looks: self.looks.clone(),
            gives: Vec::new(),
            #[cfg(test)]
            anew: Default::default(),
        }
    }
}

impl Gather<'_> {
    #[cfg(test)]
    fn count_anew(&self, of: usize, more: usize) {
        self.anew[of].fetch_add(more, std::sync::atomic::Ordering::Relaxed);
    }

    /// The light of a model, and its layers by the sides of the cube.
    fn model(
        &self,
        e: &modkit_core::Entity,
        from: (&[Vec3], &Solved, &[Circuit]),
    ) -> Option<(ModelAmbient, [Parts; 6])> {
        if e.class() == crate::format::MODEL_DOOR {
            // The hinge can be inside the jamb. Each direction of the ambient
            // cube samples the side facing it, just clear of the panel.
            let (panel, yaw) = scene::panel(e)?;
            let rotation = glam::Quat::from_rotation_z(yaw.to_radians());
            let centre = e.origin() + rotation * ((panel.min + panel.max) * 0.5);
            let half = (panel.max - panel.min) * 0.5;
            let across = if half.x <= half.y { Vec3::X } else { Vec3::Y };
            let offset = rotation * across * (half.dot(across) + 0.5);
            let side = |axis: Vec3| centre + offset * axis.dot(offset).signum();
            let (cube, layers) = self.cube(side, from);
            let light = ModelAmbient {
                cube,
                ..Default::default()
            };
            return Some((light, layers));
        }
        let number = |key| {
            e.get(key)
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|h| h.is_finite())
                .unwrap_or(0.)
        };
        let yaw = e
            .get("angles")
            .and_then(modkit_core::parse_vec3)
            .unwrap_or_default()
            .y
            .to_radians();
        let offset = glam::Quat::from_rotation_z(yaw) * Vec3::X * number("_lightingforward");
        let start = e.origin() + offset + Vec3::Z * number("_lightingheight");
        let (cube, mut layers) = self.ambient(start, from)?;
        let mut light = ModelAmbient {
            cube,
            suppress_self_illum: e.get("_noselfillum") == Some("1"),
            ..Default::default()
        };
        let span = number("_lightingspan");
        if span > 0. {
            let step = span / 11.;
            let mut peak = 0.;
            let mut levels = [0.; 12];
            for (i, level) in levels.iter_mut().enumerate() {
                let there = if i == 0 {
                    Some((light.cube, layers.clone()))
                } else {
                    self.ambient(start + Vec3::Z * (i as f32 * step), from)
                };
                if let Some((cube, own)) = there {
                    *level = cube.iter().sum::<Vec3>().element_sum();
                    if *level > peak {
                        peak = *level;
                        (light.cube, layers) = (cube, own);
                    }
                }
            }
            if peak > 0. {
                light.profile = Some(VerticalLight {
                    base: start.z,
                    step,
                    levels: levels.map(|l| l / peak),
                });
            }
        }
        Some((light, layers))
    }

    /// Runs `work` with the lamps that a style added as the only light; not for other files.
    fn of_lamps<T>(&mut self, before: &Before, work: impl FnOnce(&Self) -> T) -> Option<T> {
        if !before.style {
            return None;
        }
        let lamps = self.lights.iter().filter(|light| light.added);
        let lamps = lamps.cloned().collect();
        let lights = std::mem::replace(&mut self.lights, lamps);
        let (switched, looks) = (
            std::mem::take(&mut self.switched),
            std::mem::take(&mut self.looks),
        );
        let done = work(self);
        (self.lights, self.switched, self.looks) = (lights, switched, looks);
        Some(done)
    }

    /// What comes from the lamps of a style to each model with light of its own that was there
    /// `before` it.
    fn more(&self, world: &World, before: &Before, solved: &Solved) -> keep::Cubes {
        let own = world.model_ambient.range(..before.count.1);
        let own: Vec<usize> = own.map(|(i, _)| *i).collect();
        let lit = in_parallel(&own, |&i| {
            let (light, _) = self.model(&world.entities[i], (&[], solved, &[]))?;
            let handed = self.handed_to(self.clear_of(world.entities[i].origin())?);
            Some((i, std::array::from_fn(|k| light.cube[k] + handed[k])))
        });
        lit.into_iter().flatten().collect()
    }

    /// The light of a texel of a new face, with the looks that are `kept`.
    fn texel(
        &self,
        (n, at): (usize, (usize, usize)),
        (lights, switched): &(Vec<&Light>, Vec<&Light>),
        kept: Option<&KeptLooks>,
    ) -> Lit {
        let slot = &self.slots[n];
        let points = self.open(|by| slot.point(at, by));
        if points.is_empty() {
            return Lit {
                buried: true,
                ..Lit::default()
            };
        }
        let place = (&points[..], &slot.normals);
        let known = kept.and_then(|kept| {
            let ways = self.looks.iter().map(|look| out(slot.normals[0], *look));
            let n = (n, at.1 * slot.luxels.0 + at.0);
            kept.looked(&self.scene, n, (points[0], ways))
        });
        #[cfg(test)]
        self.count_anew(0, usize::from(known.is_none()));
        let looked = known.unwrap_or_else(|| Arc::new(self.looked(place, &ALL)));
        Lit {
            switched: self.switched_by(&points, &slot.normals, switched),
            ..self.lit(place, (lights, &ALL), looked)
        }
    }

    /// The points spread over a texel that are not inside something solid, the one nearest to
    /// its middle first. `at` gives the point off the middle by (-0.5 to 0.5 of a texel).
    fn open(&self, at: impl Fn(Vec2) -> Vec3) -> Vec<Vec3> {
        let part = |n: usize| (n as f32 + 0.5) / ACROSS as f32 - 0.5;
        let mut parts: Vec<Vec2> = (0..ACROSS * ACROSS)
            .map(|n| Vec2::new(part(n % ACROSS), part(n / ACROSS)))
            .collect();
        parts.sort_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
        let points = parts.into_iter().map(at);
        points.filter(|p| !self.scene.buried(*p)).collect()
    }

    /// A fixture pivot can sit on a wall or the floor. Sample just clear of
    /// that surface, using the same shadow and bounce paths as the room. The layers of light
    /// through doors are by the sides of the cube.
    fn ambient(
        &self,
        origin: Vec3,
        from: (&[Vec3], &Solved, &[Circuit]),
    ) -> Option<([Vec3; 6], [Parts; 6])> {
        let point = self.clear_of(origin)?;
        Some(self.cube(|_| point, from))
    }

    fn clear_of(&self, origin: Vec3) -> Option<Vec3> {
        let mut point = origin;
        for axis in CUBE_AXES {
            if self.scene.buried(origin + axis) {
                point -= axis;
            }
        }
        (!self.scene.buried(point)).then_some(point)
    }

    fn cube(
        &self,
        point: impl Fn(Vec3) -> Vec3,
        (plain, solved, bounced): (&[Vec3], &Solved, &[Circuit]),
    ) -> ([Vec3; 6], [Parts; 6]) {
        let mut layers: [Parts; 6] = Default::default();
        let mut cube = [Vec3::ZERO; 6];
        for ((axis, cube), layers) in CUBE_AXES.into_iter().zip(&mut cube).zip(&mut layers) {
            let normals = [axis; 4];
            let points = [point(axis)];
            let mut lit = self.gather(&points, &normals);
            lit.switched = self.switched(&points, &normals);
            let light = self.finish(&lit, &normals, plain);
            *layers = self.through(&lit, &normals, solved, &light);
            layers.extend(lit.switched.iter().cloned());
            self.bounced_switched(&lit, &normals, bounced, layers);
            *cube = light[0];
        }
        (cube, layers)
    }

    /// The light of a texel with these points.
    fn gather(&self, points: &[Vec3], normals: &Normals) -> Lit {
        let lights: Vec<&Light> = self.lights.iter().collect();
        self.gather_by((points, normals), &lights, &ALL)
    }

    /// The same of these lights, and of nothing but the rays that count, each with how far it goes.
    fn gather_by(
        &self,
        (points, normals): (&[Vec3], &Normals),
        lights: &[&Light],
        counts: &Counts,
    ) -> Lit {
        let looked = Arc::new(self.looked((points, normals), counts));
        self.lit((points, normals), (lights, counts), looked)
    }

    /// What these lights bring, with what the looks do.
    fn lit(
        &self,
        (points, normals): (&[Vec3], &Normals),
        (lights, counts): (&[&Light], &Counts),
        looked: Arc<Looked>,
    ) -> Lit {
        let (mut settled, mut through) = (looked.settled, looked.through.clone());
        for light in lights {
            let lamp = |ray, limit| (counts.lamp)(light, ray, limit);
            let (arrives, more) = shine_by(light, &self.scene, (points, normals), &lamp);
            for (sum, light) in settled.iter_mut().zip(arrives) {
                *sum += light;
            }
            more.into_iter()
                .for_each(|(open, light)| part(&mut through, open, light));
        }
        Lit {
            settled,
            looked,
            through,
            ..Lit::default()
        }
    }

    /// What comes along a look with these doors open, and the closed one it ends at.
    fn handed(
        &self,
        scene: &Scene,
        ray: Ray,
        (open, trail): (Open, Option<&Trail>),
    ) -> (Handed, Option<u16>) {
        let look = scene.look(ray, open);
        if let Some(trail) = trail {
            trail.note(ray, look.far);
        }
        let mut known = Vec::new();
        let (light, open) = match look.seen {
            Seen::Sky => (self.sky, None),
            Seen::Dark => (Vec3::ZERO, None),
            Seen::Face(face, p) => match face.glow {
                Glow::Map { .. } => {
                    known = scene.passed(face, p);
                    (scene.baked(face, p) * face.reflects, None)
                }
                Glow::New { slot } => {
                    let texel = self.slots[slot].texel_at(p) as u32;
                    (Vec3::ZERO, Some((texel, face.reflects)))
                }
            },
        };
        let light = light + look.through;
        (Handed { light, open, known }, look.door)
    }

    /// What a texel of a new face gives of its `light`.
    fn given(&self, light: &[Vec3], texel: usize) -> Vec3 {
        light[texel] * self.gives[texel]
    }

    /// For each of a face's normals, one over all its looks' weights.
    fn weights(&self, normals: &Normals) -> Weights {
        let local = normals.map(|n| into(normals[0], n));
        let all = local.map(|n| self.looks.iter().map(|l| weight(*l, n)).sum::<f32>());
        Weights {
            normals: local,
            scale: all.map(|sum| 1. / sum.max(1e-6)),
        }
    }

    /// The texel's whole light, once the new faces' is settled.
    fn finish(&self, lit: &Lit, normals: &Normals, plain: &[Vec3]) -> Texel {
        level(self.whole(lit, normals, plain))
    }

    fn whole(&self, lit: &Lit, normals: &Normals, plain: &[Vec3]) -> Texel {
        let mut light = lit.settled;
        let weights = self.weights(normals);
        for link in &lit.looked.open {
            let handed = self.given(plain, link.texel());
            add(&mut light, handed, &weights, self.looks[link.look()]);
        }
        light
    }

    /// The layers of every new texel: of switched lamps, and of all light through doors.
    fn layers(
        &self,
        lit: &[Lit],
        texels: &[(u32, u16, u16)],
        solved: &Solved,
        bounced: &[Circuit],
    ) -> Vec<Parts> {
        let all: Vec<_> = lit.iter().zip(texels).collect();
        in_parallel(&all, |(lit, (n, ..))| {
            self.layers_of(lit, &self.slots[*n as usize].normals, solved, bounced)
        })
    }

    fn layers_of(
        &self,
        lit: &Lit,
        normals: &Normals,
        solved: &Solved,
        bounced: &[Circuit],
    ) -> Parts {
        let mut parts = lit.switched.clone();
        if !lit.buried {
            self.bounced_switched(lit, normals, bounced, &mut parts);
        }
        if !solved.open.is_empty() && !lit.buried {
            let shut = self.whole(lit, normals, &solved.shut);
            parts.extend(self.through(lit, normals, solved, &shut));
        }
        parts
    }
}

/// Has the three directions together come to the plain light.
fn level(light: Texel) -> Texel {
    let mean = (light[1] + light[2] + light[3]) / 3.;
    let level = Vec3::from_array([0, 1, 2].map(|c| match mean[c] > 0. {
        true => light[0][c] / mean[c],
        false => 0.,
    }));
    [
        light[0],
        light[1] * level,
        light[2] * level,
        light[3] * level,
    ]
}

/// Adds to the light that comes with these doors open.
fn part(parts: &mut Vec<(Open, Texel)>, open: Open, light: Texel) {
    match parts.iter_mut().find(|(o, _)| *o == open) {
        Some((_, sum)) => sum.iter_mut().zip(light).for_each(|(sum, l)| *sum += l),
        None => parts.push((open, light)),
    }
}

#[derive(Clone)]
struct Handed {
    light: Vec3,
    /// What more it is with doors open, of a face of the map with layers for that.
    known: Vec<(Open, Vec3)>,
    /// And that of a new face: its texel and reflectivity.
    open: Option<(u32, Vec3)>,
}

/// Light straight from one light, averaged over a texel's points: with every door closed, and what
/// more comes with some open.
fn shine(
    light: &Light,
    scene: &Scene,
    points: &[Vec3],
    normals: &Normals,
) -> (Texel, Vec<(Open, Texel)>) {
    shine_by(light, scene, (points, normals), &|_, _| true)
}

type Ray = (Vec3, Vec3);

/// Which rays, from a point along a way, count: those to a lamp, of a length, and the looks.
struct Counts<'a> {
    lamp: &'a dyn Fn(&Light, Ray, f32) -> bool,
    look: &'a dyn Fn(Ray) -> bool,
    /// Where the looks are noted.
    trail: Option<&'a Trail>,
}

const ALL: Counts = Counts {
    lamp: &|_, _, _| true,
    look: &|_| true,
    trail: None,
};

fn shine_by(
    light: &Light,
    scene: &Scene,
    (points, normals): (&[Vec3], &Normals),
    counts: &dyn Fn(Ray, f32) -> bool,
) -> (Texel, Vec<(Open, Texel)>) {
    let (mut shut, mut through) = (Texel::default(), Vec::new());
    let mut last = None;
    for (n, &p) in points.iter().enumerate() {
        let spread = ((n as f32 + 0.5) / points.len() as f32, n as f32 * 0.618_034);
        let Some(ray) = light.arrive(p, spread) else {
            continue;
        };
        // As the compiler, nothing from behind the face, whatever its material's bumps.
        if ray.toward.dot(normals[0]) <= 0. {
            continue;
        }
        let far = ray.source.map_or(f32::INFINITY, |s| s.distance(p));
        if !counts((p, ray.toward), far) {
            continue;
        }
        let arrives = match ray.source {
            Some(source) => scene.clear(p, source, &mut last),
            None => scene.sees_sky(p, ray.toward),
        };
        let Some(open) = arrives else {
            continue;
        };
        let light = normals.map(|normal| ray.color * ray.toward.dot(normal).max(0.));
        match open == Open::NO {
            true => shut.iter_mut().zip(light).for_each(|(sum, l)| *sum += l),
            false => part(&mut through, open, light),
        }
    }
    let mean = |sum: Texel| sum.map(|light| light / points.len() as f32);
    let through = through.into_iter().map(|(open, sum)| (open, mean(sum)));
    (mean(shut), through.collect())
}

#[derive(Clone, Copy)]
struct Weights {
    normals: [Vec3; 4],
    scale: [f32; 4],
}

/// How much a look counts for a normal, given that looks crowd toward +z.
fn weight(look: Vec3, normal: Vec3) -> f32 {
    look.dot(normal).max(0.) / look.z
}

fn add(sum: &mut Texel, light: Vec3, weights: &Weights, look: Vec3) {
    for (n, sum) in sum.iter_mut().enumerate() {
        *sum += light * weight(look, weights.normals[n]) * weights.scale[n];
    }
}

/// A direction about +z turned about a normal, and back.
fn out(normal: Vec3, look: Vec3) -> Vec3 {
    let (a, b) = normal.any_orthonormal_pair();
    a * look.x + b * look.y + normal * look.z
}
fn into(normal: Vec3, way: Vec3) -> Vec3 {
    let (a, b) = normal.any_orthonormal_pair();
    Vec3::new(way.dot(a), way.dot(b), way.dot(normal))
}

/// Passes light between the new faces until it no longer changes; `shines` is the light each
/// texel has of its own.
fn settle(lit: &[Lit], shines: &[Option<f32>], gives: &[Vec3]) -> Vec<Vec3> {
    let all: Vec<_> = lit.iter().zip(shines).collect();
    let mut light: Vec<Vec3> = all
        .iter()
        .map(|(t, s)| scene::shown(t.settled[0], **s))
        .collect();
    for _ in 0..BOUNCES {
        let given: Vec<Vec3> = light.iter().zip(gives).map(|(l, r)| *l * *r).collect();
        let pass = |(t, own): &(&Lit, &Option<f32>)| {
            let handed = t.looked.open.iter().map(|link| given[link.texel()]);
            let falls = t.settled[0] + handed.sum::<Vec3>() / LOOKS as f32;
            scene::shown(falls, **own)
        };
        let next = in_parallel(&all, pass);
        let change = next
            .iter()
            .zip(&light)
            .map(|(a, b)| (*a - *b).abs().max_element());
        let change = change.fold(0., f32::max);
        light = next;
        if change < SETTLED {
            break;
        }
    }
    light
}

/// Gives the `hidden` ones of a face's texels the light of the nearest one that is not `buried`
/// in something solid, so that no dark shows at the edge between them.
fn uncover(
    light: &mut [Texel],
    (w, h): (usize, usize),
    buried: impl Fn(usize) -> bool,
    hidden: impl Fn(usize) -> bool,
) {
    if !(0..w * h).any(&hidden) {
        return;
    }
    let open: Vec<_> = (0..w * h)
        .filter(|&n| !buried(n))
        .map(|n| (n % w, n / w))
        .collect();
    for n in (0..w * h).filter(|&n| hidden(n)) {
        let far = |&(x, y): &(usize, usize)| x.abs_diff(n % w).pow(2) + y.abs_diff(n / w).pow(2);
        if let Some(&(x, y)) = open.iter().min_by_key(|at| far(at)) {
            light[n] = light[y * w + x];
        }
    }
}
