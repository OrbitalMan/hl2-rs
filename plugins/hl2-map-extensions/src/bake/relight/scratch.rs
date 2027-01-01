//! The light of the whole installed map made from nothing: by its record alone, as the map's
//! compiler did, for a style whose sun stands elsewhere than the map's. Nothing of the compiled
//! light is used. The files of the map are lit over it as over compiled light.

use super::{Before, Face, Patch, faces_of, hills};
use crate::bake::handed::{cube_of, places};
use crate::bake::inputs::{self, Sum};
use crate::bake::keep::{Baked, Bakes, Cubes, Faces, Keys, Models, Past};
use crate::bake::layers::Layer;
use crate::bake::lights;
use crate::bake::looks::Looks;
use crate::bake::page::{Sheet, Texel};
use crate::bake::props::Props;
use crate::bake::scene::{self, Scene, Seen, Shape};
use crate::bake::supply::{Place, Supply};
use crate::bake::{ALL, Crew, Gather, Lit, Name, Open, looks, settle, uncover};
use crate::geometry::Aabb;
use crate::standing;
use glam::{Vec2, Vec3};
use modkit_core::World;
use modkit_core::world_extension::ModelShapes;
use std::hash::Hash;
use std::sync::Arc;

/// Lights the installed map by its record, which has the style's sun by now; no light sample has
/// any light yet. The light is what `supply` has of this `name`.
pub(crate) fn from_nothing(
    world: &mut World,
    models: &dyn ModelShapes,
    (supply, name): (&mut Supply, &Name),
) {
    let mut before = Before::new(world, false);
    standing::lend(world, &mut before);
    let light = supply.light((world, &[]), name, |crew| Scratch {
        crew,
        world,
        before: &before,
        props: Props::new(world, models),
    });
    light.faces.old.iter().for_each(|patch| patch.stay(world));
    light.light_models(world, (before.count.1, before.volumes));
    before.end_standing(world);
}

struct Scratch<'a> {
    crew: Crew,
    world: &'a World,
    before: &'a Before,
    props: Props,
}

/// How closely light is looked at.
struct Care {
    /// Looks from a texel, and from a light sample.
    looks: (usize, usize),
    /// How many texels each way share the looks of one: what faces hand on changes slowly.
    step: usize,
    /// A lamp that brings a face no more than this is left out.
    faint: f32,
    /// Whether light straight from lamps is averaged over a texel.
    spread: bool,
}

const FINISHED: Care = Care {
    looks: (128, 162),
    step: 2,
    faint: 0.,
    spread: true,
};
const DRAFT: Care = Care {
    looks: (16, 32),
    step: 4,
    faint: 0.004,
    spread: false,
};

impl Bakes for Scratch<'_> {
    fn keys(&self) -> Keys {
        let all = inputs::faces(self.world, self.before, &self.props, &[]);
        let own = Sum::of(|sum| {
            ("from nothing", all).hash(sum);
            for (place, least) in least(self.world) {
                sum.place(place.min);
                sum.place(place.max);
                least.to_bits().hash(sum);
            }
        });
        (own, own)
    }

    fn draft(&self, place: Place, _: Option<&Past>) -> Baked {
        Baked {
            place,
            faces: Arc::new(self.light(&DRAFT)),
            models: Arc::default(),
        }
    }

    fn entities(&self) -> (Vec<u64>, usize) {
        Default::default()
    }

    fn faces(&mut self, _: (Option<&Faces>, Option<&Looks>)) -> (Faces, Option<Looks>) {
        (self.light(&FINISHED), None)
    }

    fn models(&mut self, _: &Faces) -> Models {
        Models::default()
    }
}

/// A texel: the number of its face, and its own there.
type At = (u32, u32);

impl Scratch<'_> {
    fn light(&self, care: &Care) -> Faces {
        let faces = faces_of(self.world, &hills(self.world), |_, _| true);
        let all = faces.iter().enumerate();
        let texels: Vec<At> = all
            .flat_map(|(f, face)| face.numbers().map(move |n| (f as u32, n)))
            .collect();
        let gather = self.gather((&faces, &texels), care.looks.0);
        let lit = gathered(&gather, (&faces, &texels), care);
        let glows = faces.iter().map(|face| {
            let surface = &self.world.surfaces[face.surface];
            std::iter::repeat_n(scene::shines(surface), face.numbers().len())
        });
        let glows: Vec<_> = glows.flatten().collect();
        let plain = settle(&lit, &glows, &gather);
        let all: Vec<_> = lit.iter().zip(&texels).collect();
        let light = gather.crew.each(&all, |(lit, (f, n))| {
            let (_, normals) = faces[*f as usize].middle(*n as usize);
            gather.finish(lit, &normals, &plain)
        });
        Faces {
            old: self.patches(&faces, &lit, light),
            samples: samples(self.world, (&gather, &plain), care.looks.1),
            ..Faces::default()
        }
    }

    /// What meets the light, with what each of the `texels` gives of its own.
    fn gather(&self, (faces, texels): (&[Face], &[At]), count: usize) -> Gather<'_> {
        let world = self.world;
        let shape = Shape {
            standing: self.before.standing.clone(),
            skybox: true,
            ..Shape::of(world)
        };
        let scene = Scene::new(world, (&shape, &self.props), &[]);
        let gives = faces.iter().flat_map(|face| {
            let gives = scene.reflects(&world.surfaces[face.surface].material);
            std::iter::repeat_n(gives, face.numbers().len())
        });
        let gives = gives.collect();
        let places = texels.iter().map(|&(f, n)| {
            let face = &faces[f as usize];
            (face.page, face.spot(n as usize, Vec2::ZERO).as_usizevec2())
        });
        let (lights, sky) = lights::all(world, world.entities.len());
        Gather {
            crew: self.crew.clone(),
            gives,
            scene,
            slots: &[],
            lights,
            switched: Vec::new(),
            sky,
            looks: looks(count),
            sheet: Some(Sheet::new(&world.lightmaps, places)),
            #[cfg(test)]
            anew: Default::default(),
        }
    }

    fn patches(&self, faces: &[Face], lit: &[Lit], mut light: Vec<Texel>) -> Vec<Patch> {
        let (least, mut first) = (least(self.world), 0);
        let patches = faces.iter().map(|face| {
            let own = first..first + face.numbers().len();
            first = own.end;
            let lit = &lit[own.clone()];
            let light = &mut light[own];
            let buried = |n: usize| lit[n].buried;
            uncover(light, face.texels, buried, buried);
            let on =
                |place: &Aabb| place.contains(face.bounds.min) && place.contains(face.bounds.max);
            for (_, least) in least.iter().filter(|(place, _)| on(place)) {
                let all = light.iter_mut().flatten();
                all.for_each(|light| *light = light.max(Vec3::splat(*least)));
            }
            Patch::anew(face, light.to_vec())
        });
        patches.collect()
    }
}

impl Patch {
    /// The face with this steady light, and the switched light it has of the map's compiler.
    fn anew(face: &Face, steady: Vec<Texel>) -> Self {
        let switched = face.layers.iter().filter(|layer| layer.style != 0);
        let switched: Vec<Layer> = switched.cloned().collect();
        // A page has the light of all styles together.
        let mut all = steady.clone();
        for layer in &switched {
            let more = all.iter_mut().flatten().zip(layer.light.iter().flatten());
            more.for_each(|(all, more)| *all += *more);
        }
        let mut patch = Self::of(face, all);
        if !switched.is_empty() {
            let plain = Layer {
                style: 0,
                light: steady,
            };
            patch.layers = std::iter::once(plain).chain(switched).collect();
        }
        patch
    }
}

/// What comes to each texel but from one another.
fn gathered(gather: &Gather, (faces, texels): (&[Face], &[At]), care: &Care) -> Vec<Lit> {
    let near = gather.crew.each(faces, |face| {
        let place = face.extent();
        let mut lights = gather.lights_at(&place);
        lights.retain(|l| l.most(place.bounds) > care.faint && !gather.hidden(l, &place));
        lights
    });
    let open = |f: usize, n: usize| {
        let mut points = gather.open(|by| faces[f].point(n, by));
        if !care.spread {
            points.truncate(1);
        }
        points
    };
    let at = |i: usize| (texels[i].0 as usize, texels[i].1 as usize);
    // The texel whose looks this one shares.
    let shared = |i: usize| {
        let (f, n) = at(i);
        let width = faces[f].texels.0;
        i - n % width % care.step - n / width % care.step * width
    };
    let all: Vec<usize> = (0..texels.len()).collect();
    let looked = gather.crew.each(&all, |&i| {
        let (f, n) = at(i);
        let points = (shared(i) == i).then(|| open(f, n));
        let points = points.filter(|points| !points.is_empty())?;
        let (_, normals) = faces[f].middle(n);
        Some(Arc::new(gather.looked((&points, &normals), &ALL)))
    });
    gather.crew.each(&all, |&i| {
        let (f, n) = at(i);
        let (_, normals) = faces[f].middle(n);
        let points = open(f, n);
        if points.is_empty() {
            return Lit {
                buried: true,
                ..Lit::default()
            };
        }
        let seen = (&points[..], &normals);
        let looked = looked[shared(i)].clone();
        let looked = looked.unwrap_or_else(|| Arc::new(gather.looked(seen, &ALL)));
        gather.lit(seen, (&near[f], &ALL), looked)
    })
}

/// The map's light samples by what they see: the sky, and the light the faces hand on. What comes
/// straight from the sun and lamps models get from the record themselves.
fn samples(world: &World, (gather, plain): (&Gather, &[Vec3]), looks: usize) -> Cubes {
    let Some(lighting) = world.lighting.as_deref() else {
        return Vec::new();
    };
    let scene = &gather.scene;
    let sheet = gather.sheet.as_ref().expect("of all faces");
    gather.crew.each(&places(lighting), |&(i, p)| {
        let cube = cube_of(looks, |look| {
            let ray = (p, look);
            let look = scene.look(ray, Open::NO);
            let light = match look.seen {
                Seen::Sky => gather.sky,
                _ => scene.lit_face(ray).map_or(Vec3::ZERO, |(face, p)| {
                    let texel = sheet.texel(scene.texel(face, p));
                    texel.map_or(Vec3::ZERO, |n| plain[n as usize] * face.reflects)
                }),
            };
            light + look.through
        });
        (i, cube)
    })
}

/// Where brush entities with `_minlight` are, and the least light their faces get
/// (Source SDK `utils/vrad/radial.cpp`).
fn least(world: &World) -> Vec<(Aabb, f32)> {
    let least = world.entities.iter().filter_map(|entity| {
        let light: f32 = entity.get("_minlight")?.trim().parse().ok()?;
        let id: usize = entity.get("model")?.strip_prefix('*')?.parse().ok()?;
        let model = world.brush_models.iter().find(|model| model.id == id)?;
        let bounds = Aabb {
            min: model.mins + entity.origin(),
            max: model.maxs + entity.origin(),
        };
        (light > 0.).then(|| (bounds.expanded(1.), (light * 128. / 255.).min(16.)))
    });
    least.collect()
}
