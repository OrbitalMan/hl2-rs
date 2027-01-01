//! What an edit of a file changes of the light that comes straight from lamps and the sun, for a
//! draft: the last finished light with that on it. What faces hand on stays as it was until the
//! finished light comes. No draft is ever the start of another, so nothing adds up.

use super::cull::Extent;
use super::doors::{Numbers, Open};
use super::layers::{self, Key, Layer, Parts, SHOWS, add_part};
use super::lights::Light;
use super::page::{Normals, Texel};
use super::relight::Changed;
use super::scene::{FAR, Scene, Then};
use super::things::each_alone;
use super::{Gather, level, shine, uncover};
use crate::geometry::Aabb;
use glam::{Vec2, Vec3};
use std::collections::BTreeSet;

/// The light that burns steadily with all doors closed.
const PLAIN: Key = Key {
    of: 0,
    open: Open::NO,
};

/// The world of the last finished light and the one of now.
pub(super) struct Edit<'a> {
    now: &'a Gather<'a>,
    /// What stood in the way then, if that is another.
    then: Option<Then<'a>>,
    pub(super) what: What,
}

/// What is another in it.
pub(super) struct What {
    solid: Changed,
    /// The lamps that came (1) and went (-1).
    lamps: Vec<(f32, Light)>,
    /// A lamp that brings a face no more than this is left out.
    faint: f32,
}

impl What {
    fn lamps(&self) -> impl Iterator<Item = &Light> {
        self.lamps.iter().map(|(_, light)| light)
    }

    /// Whether the faces in this room may hand on other light of steady lamps.
    pub(super) fn hands_on(&self, room: Aabb) -> bool {
        let enough = self.faint * DIM;
        let lit = |light: &Light| light.hands_on(room) && light.most(room) > enough;
        self.solid.within(room) || self.lamps().any(lit)
    }
}

/// A lamp is dim where it brings no more than so often what shows.
const DIM: f32 = 8.;

/// What of it a face may see.
pub(super) struct Reached<'a> {
    edit: &'a Edit<'a>,
    lamps: Vec<&'a (f32, Light)>,
    /// The others with a change in their way.
    shaded: Vec<&'a Light>,
    /// All that shine on it now.
    near: Vec<&'a Light>,
}

/// What a texel gets more, and the least it has now, of each layer.
#[derive(Default)]
pub(super) struct Change {
    more: Parts,
    least: Parts,
    /// Inside something solid, and whether it was before.
    buried: bool,
    was_buried: bool,
}

/// A face with texels on it.
pub(super) trait Grid: Sync {
    fn size(&self) -> (usize, usize);
    /// A point of a texel, off its middle by so much of one.
    fn place(&self, texel: usize, by: Vec2) -> Vec3;
    fn normals(&self, texel: usize) -> Normals;
    /// A texel's finished light has none of the lamps of a file where they bring no more.
    fn least(&self, _texel: usize) -> f32 {
        0.
    }
}

impl<'a> Edit<'a> {
    /// `then`: what stood in the way, if that is another, and where. `last`: the lights there
    /// were; without, those of the map.
    pub(super) fn new(
        now: &'a Gather<'a>,
        (then, solid): (Option<Then<'a>>, Changed),
        (last, faint): (Option<&[Light]>, f32),
    ) -> Self {
        let lights = now.lights.iter().chain(&now.switched);
        let [come, gone] = match last {
            Some(last) => each_alone(&lights.cloned().collect::<Vec<_>>(), last),
            None => [lights.filter(|l| l.added).cloned().collect(), Vec::new()],
        };
        let come = come.into_iter().map(|light| (1., light));
        let gone = gone.into_iter().map(|light| (-1., light));
        Self {
            now,
            then,
            what: What {
                solid,
                lamps: come.chain(gone).collect(),
                faint,
            },
        }
    }

    fn then(&self) -> &Scene<'a> {
        self.then
            .as_ref()
            .map_or(&self.now.scene, |then| &then.scene)
    }

    /// What stands in the way of a lamp that came, or stood in that of one that went.
    fn around(&self, by: f32) -> &Scene<'a> {
        match by > 0. {
            true => &self.now.scene,
            false => self.then(),
        }
    }

    fn shines(&self, light: &Light, place: &Extent) -> bool {
        light.may_reach(place) && (light.is_sun() || light.most(place.bounds) > self.what.faint)
    }

    /// What a face sees of it that had all the light of then, but for the lamps that do not `count`.
    pub(super) fn reached(
        &self,
        place: &Extent,
        count: impl Fn(&Light) -> bool,
    ) -> Option<Reached<'_>> {
        let lamps = self.what.lamps.iter().filter(|(by, light)| {
            count(light) && self.shines(light, place) && !self.around(*by).hides(light, place)
        });
        let lamps: Vec<_> = lamps.collect();
        let near = self.now.lights.iter().chain(&self.now.switched);
        let near: Vec<&Light> = near.filter(|light| self.shines(light, place)).collect();
        let other = |light: &&&Light| !self.what.lamps().any(|own| own == **light);
        let shaded = near.iter().filter(other);
        let shaded = shaded.filter(|light| self.what.solid.between(&light.shaft(place)));
        let shaded: Vec<&Light> = shaded.copied().collect();
        let some = !lamps.is_empty() || !shaded.is_empty() || self.what.solid.within(place.bounds);
        some.then_some(Reached {
            edit: self,
            lamps,
            shaded,
            near,
        })
    }
}

impl Reached<'_> {
    /// The points of a texel to look at, of those that are not inside something solid. One tells
    /// how much there is of dim lamps. `None`: too little comes to it to show.
    fn points(&self, now: &Gather, at: impl Fn(Vec2) -> Vec3) -> Option<Vec<Vec3>> {
        let middle = at(Vec2::ZERO);
        let point = Aabb {
            min: middle,
            max: middle,
        };
        let most = self.lamps.iter().map(|(_, light)| match light.is_sun() {
            true => f32::INFINITY,
            false => light.most(point),
        });
        let (most, faint) = (most.fold(0., f32::max), self.edit.what.faint);
        let lamps_alone = self.shaded.is_empty() && !self.edit.what.solid.within(point);
        if lamps_alone && most <= faint {
            return None;
        }
        let one = lamps_alone && most <= faint * DIM && !now.scene.buried(middle);
        Some(match one {
            true => vec![middle],
            false => now.open(at),
        })
    }

    fn change(&self, (points, normals): (&[Vec3], &Normals), least: f32) -> Change {
        let mut change = Change::default();
        let (edit, now, at) = (self.edit, &self.edit.now.scene, (points, normals));
        for by in [1., -1.] {
            let mut all = Parts::new();
            for (_, light) in self.lamps.iter().filter(|(own, _)| *own == by) {
                let parts = straight(light, edit.around(by), at);
                parts.for_each(|part| add_part(&mut all, part, 1.));
            }
            all.retain(|(key, light)| *key != PLAIN || light[0].max_element() > least);
            let all = all.into_iter();
            all.for_each(|part| add_part(&mut change.more, part, by));
        }
        let first = points[0];
        let meets = |light: &&&Light| {
            light.arrive(first, (0., 0.)).is_some_and(|ray| {
                let far = ray.source.map_or(FAR, |source| source.distance(first));
                edit.what.solid.meets((first, ray.toward), far)
            })
        };
        let whole = edit.then.as_ref().is_none_or(|then| then.whole);
        let mut raised = false;
        for light in self.shaded.iter().filter(meets) {
            let mut turned = Parts::new();
            straight(light, now, at).for_each(|part| add_part(&mut turned, part, 1.));
            straight(light, edit.then(), at).for_each(|part| add_part(&mut turned, part, -1.));
            for (key, light) in turned {
                let turned = match whole {
                    true => light,
                    false => light.map(|light| light.min(Vec3::ZERO)),
                };
                raised |= turned != light;
                if turned[0] != Vec3::ZERO {
                    add_part(&mut change.more, (key, turned), 1.);
                }
            }
        }
        if raised {
            // Of some of what is gone only the room is known, and it may have let light past.
            for light in &self.near {
                straight(light, now, at).for_each(|part| add_part(&mut change.least, part, 1.));
            }
        }
        change
    }
}

impl Change {
    /// What light of a layer comes to with it.
    pub(super) fn of(&self, key: Key, light: Texel) -> Texel {
        let part = |parts: &Parts| parts.iter().find(|(own, _)| *own == key).map(|(_, l)| *l);
        let (more, least) = (part(&self.more), part(&self.least));
        if more.is_none() && least.is_none() {
            return light;
        }
        let more = more.unwrap_or_default();
        std::array::from_fn(|k| {
            let least = least.map_or(Vec3::MIN, |least| least[k]);
            (light[k] + more[k]).max(least).max(key.least())
        })
    }

    /// Leaves out the layers that do not `count`.
    pub(super) fn only(&mut self, count: impl Fn(&Key) -> bool) {
        self.more.retain(|(key, _)| *key == PLAIN || count(key));
        self.least.retain(|(key, _)| *key == PLAIN || count(key));
    }

    /// Whether it changes `light`, all that burns steadily, or any other by more than `faint`.
    fn shows(&self, light: &Texel, faint: f32) -> bool {
        let turned = |parts: &Parts| {
            parts.iter().any(|(key, part)| {
                let now = match *key == PLAIN {
                    true => self.of(*key, *light)[0] - light[0],
                    false => part[0],
                };
                now.abs().max_element() > faint
            })
        };
        self.buried && !self.was_buried || turned(&self.more) || turned(&self.least)
    }
}

/// What comes of an edit on each of the texels of these faces, if any of it reaches them.
pub(super) fn changes<F: Grid>(
    faces: &[F],
    reached: &[Option<Reached>],
    now: &Gather,
) -> Vec<Vec<Change>> {
    let count = |f: usize| match reached[f] {
        Some(_) => faces[f].size().0 * faces[f].size().1,
        None => 0,
    };
    let texels = (0..faces.len()).flat_map(|f| (0..count(f)).map(move |n| (f, n)));
    let texels: Vec<(usize, usize)> = texels.collect();
    let all = now.crew.each(&texels, |&(f, n)| {
        let (face, reached) = (&faces[f], reached[f].as_ref().expect("looked for"));
        let Some(points) = reached.points(now, |by| face.place(n, by)) else {
            return Change::default();
        };
        if points.is_empty() {
            let was_buried = reached.edit.then().buried(face.place(n, Vec2::ZERO));
            return Change {
                buried: true,
                was_buried,
                ..Change::default()
            };
        }
        reached.change((&points, &face.normals(n)), face.least(n))
    });
    let mut all = all.into_iter();
    (0..faces.len())
        .map(|f| all.by_ref().take(count(f)).collect())
        .collect()
}

/// What comes straight from a light, by the doors that have to be open.
fn straight(
    light: &Light,
    scene: &Scene,
    (points, normals): (&[Vec3], &Normals),
) -> impl Iterator<Item = (Key, Texel)> + use<> {
    let (shut, through) = shine(light, scene, points, normals);
    let of = light.style;
    let all = std::iter::once((Open::NO, shut)).chain(through);
    let all = all.filter(|(_, light)| light[0] != Vec3::ZERO);
    all.map(move |(open, light)| (Key { of, open }, level(light)))
}

/// The light a face has: plain, and by style if some of it is switched.
pub(super) struct Held {
    pub(super) plain: Vec<Texel>,
    pub(super) layers: Vec<Layer>,
}

impl Held {
    /// Whether these changes of its texels show on it.
    pub(super) fn shows(&self, all: &[Change], faint: f32) -> bool {
        let mut all = all.iter().zip(&self.plain);
        all.any(|(change, light)| change.shows(light, faint))
    }

    /// Takes those of a face of this `size`. `hides`: what lies inside something solid is out of
    /// sight, whether or not it did before.
    pub(super) fn take(
        &mut self,
        all: &[Change],
        (size, hides): ((usize, usize), bool),
        numbers: &mut Numbers,
    ) {
        let parts = all.iter().flat_map(|c| c.more.iter().chain(&c.least));
        let keys: BTreeSet<Key> = parts.map(|(key, _)| *key).collect();
        let turn = |key: Key, light: &mut Vec<Texel>| {
            let all = light.iter_mut().zip(all);
            all.for_each(|(light, change)| *light = change.of(key, *light));
        };
        for key in keys {
            if key == PLAIN {
                turn(key, &mut self.plain);
                continue;
            }
            let style = numbers.style(key);
            if let Some(layer) = self.layers.iter_mut().find(|layer| layer.style == style) {
                turn(key, &mut layer.light);
                continue;
            }
            let mut light = vec![Texel::default(); self.plain.len()];
            turn(key, &mut light);
            let enough = numbers.enough(style).unwrap_or(SHOWS);
            if light.iter().any(|l| l[0].abs().max_element() > enough) {
                self.layers.push(Layer { style, light });
            }
        }
        let buried = |n: usize| all[n].buried;
        let hidden = |n: usize| all[n].buried && (hides || !all[n].was_buried);
        let layers = self.layers.iter_mut().map(|layer| &mut layer.light);
        for light in std::iter::once(&mut self.plain).chain(layers) {
            uncover(light, size, buried, hidden);
        }
        layers::begin_with(&mut self.layers, &self.plain);
    }
}
