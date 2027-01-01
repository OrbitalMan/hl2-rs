//! Light through doors. A map file's door stands closed in the plain light. What comes more with it
//! open is a layer of its own, and another for each circuit whose lamps shine through it. Light
//! adds up, so such parts give any state of the doors: for two in a row, what comes through both
//! is a part more. Only pairs are followed: a third door stays closed.

use super::inputs::Sum;
use super::layers::{Circuit, Key, Parts};
use super::page::{Normals, Texel};
use super::{Gather, Handed, Lit, SETTLED, Weights, add, level};
use crate::circuits;
use glam::Vec3;
use modkit_core::{Entity, World};
use std::collections::BTreeMap;
use std::hash::Hash;

/// Light through two doors that is nowhere more than this is left out.
const PAIR_SHOWS: f32 = 0.02;
/// Less than this is none at all.
const NONE: f32 = 1e-4;
/// How often it may pass between new faces.
const BOUNCES: usize = 16;

/// The doors that are open, all others being closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Open(pub(super) [Option<u16>; 2]);

impl Open {
    pub(super) const NO: Self = Self([None; 2]);

    /// With one more, if that is not too many.
    pub(super) fn with(self, door: u16) -> Option<Self> {
        match self.0 {
            [None, _] => Some(Self([Some(door), None])),
            [Some(a), None] => Some(Self([Some(a.min(door)), Some(a.max(door))])),
            _ => None,
        }
    }
    pub(super) fn has(self, door: u16) -> bool {
        self.0.contains(&Some(door))
    }
    pub(super) fn doors(self) -> impl Iterator<Item = u16> {
        self.0.into_iter().flatten()
    }
    pub(super) fn within(self, other: Self) -> bool {
        self.doors().all(|door| other.has(door))
    }
    fn count(self) -> usize {
        self.doors().count()
    }
}

/// The names of the doors that let no light through when closed, by number. The leaves of a
/// double door share theirs.
#[derive(Default)]
pub(super) struct Doors(Vec<String>);

impl Doors {
    pub(super) fn of(entities: &[Entity]) -> Self {
        let mut names = Vec::<String>::new();
        for name in entities.iter().filter_map(circuits::door) {
            if !names.iter().any(|n| n == name) {
                names.push(name.to_owned());
            }
        }
        Self(names)
    }
    pub(super) fn number(&self, entity: &Entity) -> Option<u16> {
        let name = circuits::door(entity)?;
        let place = self.0.iter().position(|n| n == name);
        place.map(|n| n as u16)
    }
    pub(super) fn count(&self) -> usize {
        self.0.len()
    }
    fn named(&self, name: &str) -> Option<u16> {
        self.0.iter().position(|n| n == name).map(|n| n as u16)
    }
}

/// The styles of the layers.
pub(super) struct Numbers {
    known: BTreeMap<Key, u16>,
    /// The first that the world has no entity for, and the next to give.
    first: u16,
    next: u16,
    doors: Doors,
}

impl Numbers {
    pub(super) fn of(world: &World) -> Self {
        let doors = Doors::of(&world.entities);
        let known = world.entities.iter().filter_map(|e| {
            let (names, of) = circuits::passage(e)?;
            let mut open = Open::NO;
            for name in names {
                open = open.with(doors.named(name)?)?;
            }
            Some((Key { of, open }, circuits::style(e)?))
        });
        let first = circuits::next_door(&world.entities);
        Self {
            known: known.collect(),
            first,
            next: first,
            doors,
        }
    }

    /// With those `given` by a bake that is kept.
    pub(super) fn known(world: &World, given: &[(Key, u16)]) -> Self {
        let mut numbers = Self::of(world);
        numbers.known.extend(given.iter().copied());
        let next = given.iter().map(|(_, style)| style + 1).max();
        numbers.next = numbers.next.max(next.unwrap_or(0));
        numbers
    }

    pub(super) fn all(&self) -> Vec<(Key, u16)> {
        self.known
            .iter()
            .map(|(key, style)| (*key, *style))
            .collect()
    }

    /// Those that the world has no entity for.
    pub(super) fn given(&self) -> Vec<(Key, u16)> {
        let given = self.known.iter().filter(|(_, style)| **style >= self.first);
        given.map(|(key, style)| (*key, *style)).collect()
    }

    pub(super) fn style(&mut self, key: Key) -> u16 {
        if key.open == Open::NO {
            return key.of;
        }
        *self.known.entry(key).or_insert_with(|| {
            self.next += 1;
            self.next - 1
        })
    }

    /// What stands for the order of the doors and the lamps' styles: a bake with others has
    /// other numbers for the same.
    pub(super) fn sum(world: &World, sum: &mut Sum) {
        Doors::of(&world.entities).0.hash(sum);
        let passages = world.entities.iter().filter_map(circuits::passage);
        let steady = passages.filter(|(_, of)| *of == 0);
        steady.for_each(|(doors, _)| doors.hash(sum));
        let own = world.entities.iter();
        let own = own.filter(|e| circuits::passage(e).is_none());
        let named = own.filter_map(|e| {
            let of = [circuits::KEY, circuits::LAMP].map(|key| e.get(key));
            Some((circuits::style(e)?, of))
        });
        let named: std::collections::BTreeSet<_> = named.collect();
        named.hash(sum);
    }

    /// The layers of steady light the world has.
    pub(super) fn steady(&self) -> BTreeMap<u16, Open> {
        let steady = self.known.iter().filter(|(key, _)| key.of == 0);
        steady.map(|(key, style)| (*style, key.open)).collect()
    }

    /// How bright a layer must be somewhere to be kept, of one through two doors.
    pub(super) fn enough(&self, style: u16) -> Option<f32> {
        let mut pairs = self.known.iter().filter(|(key, _)| key.open.count() == 2);
        pairs.any(|(_, s)| *s == style).then_some(PAIR_SHOWS)
    }

    /// How many pairs of doors let through only what is too little to see, of those that had no
    /// layer before.
    pub(super) fn faint(&self, steady: &[Open], used: impl Fn(u16) -> bool) -> usize {
        let pairs = self.known.iter().filter(|(key, _)| key.open.count() == 2);
        let mut seen: BTreeMap<Open, bool> = steady.iter().map(|o| (*o, false)).collect();
        for (key, style) in pairs {
            *seen.entry(key.open).or_default() |= *style < self.first || used(*style);
        }
        seen.values().filter(|used| !**used).count()
    }

    /// The entities for the styles in use that have none.
    pub(super) fn passages(&self, used: impl Fn(u16) -> bool) -> Vec<Entity> {
        let new = self.known.iter();
        let new = new.filter(|(_, style)| **style >= self.first && used(**style));
        new.map(|(key, style)| {
            let names = key
                .open
                .doors()
                .map(|d| self.doors.0[usize::from(d)].as_str());
            circuits::passes(&names.collect::<Vec<_>>(), key.of, *style)
        })
        .collect()
    }
}

impl Lit {
    /// Door paths that can contribute even when there are no new faces. A look
    /// crossing two doors also sees the first door open with the second shut.
    fn paths(&self, of: u16) -> Vec<Open> {
        let mut paths = Vec::new();
        let mut note = |open: Open| {
            if !paths.contains(&open) {
                paths.push(open);
            }
        };
        if of == 0 {
            self.through.iter().for_each(|(open, _)| note(*open));
        } else {
            self.switched
                .iter()
                .filter(|(k, _)| k.of == of && k.open != Open::NO)
                .for_each(|(k, _)| note(k.open));
        }
        for crossing in &self.looked.crossings {
            let past = crossing.doors.into_iter().flatten();
            let past = past.fold(Open::NO, |all, door| {
                let path = all.with(door).unwrap_or(all);
                note(path);
                path
            });
            if of == 0 {
                for (known, _) in crossing.hits.iter().flat_map(|hit| &hit.known) {
                    note(*known);
                    for (a, b) in past
                        .doors()
                        .flat_map(|a| known.doors().map(move |b| (a, b)))
                    {
                        let both = Open::NO.with(a).and_then(|open| open.with(b));
                        both.filter(|_| a != b).into_iter().for_each(&mut note);
                    }
                }
            }
        }
        paths
    }
}

/// A look that ends at a closed door: what comes from there, and what then with that door open,
/// and with the next one open too if it ends at one again.
#[derive(Clone)]
pub(super) struct Crossing {
    look: u16,
    doors: [Option<u16>; 2],
    hits: Vec<Handed>,
}

impl Crossing {
    pub(super) fn new(
        look: usize,
        shut: Handed,
        door: u16,
        open: impl Fn(Open) -> (Handed, Option<u16>),
    ) -> Self {
        let first = Open([Some(door), None]);
        let (one, next) = open(first);
        let mut hits = vec![shut, one];
        if let Some(both) = next.and_then(|next| first.with(next)) {
            hits.push(open(both).0);
        }
        Self {
            look: look as u16,
            doors: [Some(door), next],
            hits,
        }
    }

    /// The same with the texels it ends at where they are now, by `to`.
    pub(super) fn moved(&self, to: impl Fn(usize) -> Option<u32>) -> Option<Self> {
        let hit = |hit: &Handed| {
            let open = match hit.open {
                Some((texel, reflects)) => Some((to(texel as usize)?, reflects)),
                None => None,
            };
            Some(Handed {
                open,
                ..hit.clone()
            })
        };
        Some(Self {
            hits: self.hits.iter().map(hit).collect::<Option<_>>()?,
            ..*self
        })
    }

    #[cfg(test)]
    pub(super) fn size(&self) -> usize {
        size_of::<Self>() + size_of_val(&self.hits[..])
    }

    /// What the look ends at with these open.
    fn hit(&self, open: Open) -> &Handed {
        let passed = self.doors.iter().map_while(|d| d.filter(|d| open.has(*d)));
        &self.hits[passed.count().min(self.hits.len() - 1)]
    }
}

/// The settled light of the new faces: with every door closed, and what more there is with some
/// open than with fewer of these.
#[derive(Clone, Default)]
pub(super) struct Solved {
    pub(super) shut: Vec<Vec3>,
    /// None for a pair whose light on new faces is too little to follow.
    pub(super) open: Vec<(Open, Vec<Vec3>)>,
    /// The pairs of doors that let too little through to see.
    pub(super) faint: Vec<Open>,
}

impl Solved {
    /// The same doors where there are no new faces.
    pub(super) fn without_new(&self) -> Self {
        let open = self.open.iter().map(|(open, _)| (*open, Vec::new()));
        Self {
            shut: Vec::new(),
            open: open.collect(),
            faint: Vec::new(),
        }
    }

    /// The parts of the light there is with these open.
    fn parts(&self, open: Open) -> Vec<(Open, &[Vec3])> {
        let own = self.open.iter();
        let own = own.filter(|(o, light)| o.within(open) && !light.is_empty());
        let own = own.map(|(o, light)| (*o, &light[..]));
        [(Open::NO, &self.shut[..])]
            .into_iter()
            .chain(own)
            .collect()
    }
}

/// The texels of the new faces.
pub(super) struct New<'a> {
    pub(super) lit: &'a [Lit],
    shines: &'a [Option<f32>],
    /// Those that have anything to do with each door.
    behind: Vec<Vec<u32>>,
}

impl<'a> New<'a> {
    pub(super) fn of(lit: &'a [Lit], shines: &'a [Option<f32>], doors: usize) -> Self {
        let mut behind = vec![Vec::new(); doors];
        for (n, lit) in lit.iter().enumerate() {
            let crossed = lit.looked.crossings.iter().filter_map(|c| c.doors[0]);
            let through = lit.through.iter().map(|(open, _)| *open);
            let through = through.chain(lit.switched.iter().map(|(key, _)| key.open));
            for door in crossed.chain(through.flat_map(Open::doors)) {
                let own: &mut Vec<u32> = &mut behind[usize::from(door)];
                if own.last() != Some(&(n as u32)) {
                    own.push(n as u32);
                }
            }
        }
        Self {
            lit,
            shines,
            behind,
        }
    }

    /// How much of what comes to a texel it takes: one that shines shows less of it.
    pub(super) fn takes(&self, n: usize) -> f32 {
        1. - self.shines[n].unwrap_or(0.).min(1.)
    }

    /// The texels that any of these doors has to do with.
    fn behind(&self, open: Open) -> Vec<u32> {
        let all = open.doors().map(|door| &self.behind[usize::from(door)]);
        let mut all: Vec<u32> = all.flatten().copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// A sum of what comes straight from the lamps of a style, also through doors.
    pub(super) fn direct(&self, style: u16) -> u64 {
        Sum::of(|sum| {
            for (n, lit) in self.lit.iter().enumerate() {
                for (key, light) in lit.switched.iter().filter(|(key, _)| key.of == style) {
                    (n, key.open.0).hash(sum);
                    light.iter().for_each(|light| sum.place(*light));
                }
            }
        })
    }
}

impl Gather<'_> {
    /// The light of style `of` that new faces have, with any doors open; `shut` with none.
    pub(super) fn solved_of(&self, new: &New, shut: Vec<Vec3>, of: u16) -> Solved {
        let count = self.scene.doors() as u16;
        let mut solved = Solved {
            shut,
            open: Vec::new(),
            faint: Vec::new(),
        };
        let mut active = vec![false; usize::from(count)];
        for door in 0..count {
            let open = Open([Some(door), None]);
            let (light, most) = self.more_everywhere(new, (&solved, open, of), NONE);
            active[usize::from(door)] = most > NONE;
            solved.open.push((open, light));
        }
        for a in 0..count {
            for b in a + 1..count {
                if !active[usize::from(a)] && !active[usize::from(b)] {
                    continue;
                }
                let open = Open([Some(a), Some(b)]);
                let (light, most) = self.more_everywhere(new, (&solved, open, of), PAIR_SHOWS);
                // The map's own faces may still have more of it.
                if most <= PAIR_SHOWS && most > NONE {
                    solved.faint.push(open);
                }
                solved.open.push((open, light));
            }
        }
        solved
    }

    /// What more light new faces have with these doors open than with fewer of them, and the most
    /// of it before it is passed on. No more than `enough` is not followed: there is none then.
    fn more_everywhere(
        &self,
        new: &New,
        (solved, open, of): (&Solved, Open, u16),
        enough: f32,
    ) -> (Vec<Vec3>, f32) {
        let parts = solved.parts(open);
        let up = Weights {
            normals: [Vec3::Z; 4],
            scale: [1. / self.looks.len() as f32; 4],
        };
        let texels = new.behind(open);
        let enters = self.crew.each(&texels, |&n| {
            let n = n as usize;
            self.enters(&new.lit[n], &up, (&parts, open, of))[0] * new.takes(n)
        });
        let most = enters.iter().map(|l| l.abs().max_element());
        let most = most.fold(0., f32::max);
        if most <= enough {
            return (Vec::new(), most);
        }
        let mut first = vec![Vec3::ZERO; new.lit.len()];
        for (n, light) in texels.iter().zip(enters) {
            first[*n as usize] = light;
        }
        let light = self.settle_from(first, |n, light| {
            passed(&new.lit[n], (light, &self.gives), open) / self.looks.len() as f32 * new.takes(n)
        });
        (light, most)
    }

    /// Passes the light that new faces have `first` on between them until it no longer changes.
    /// `gets` gives what a texel gets of the light all have.
    pub(super) fn settle_from(
        &self,
        first: Vec<Vec3>,
        gets: impl Fn(usize, &[Vec3]) -> Vec3 + Sync,
    ) -> Vec<Vec3> {
        let all: Vec<(usize, &Vec3)> = first.iter().enumerate().collect();
        let mut light = first.clone();
        for _ in 0..BOUNCES {
            let next = self.crew.each(&all, |&(n, first)| *first + gets(n, &light));
            let changes = next.iter().zip(&light);
            let changes = changes.map(|(a, b)| (*a - *b).abs().max_element());
            let most = changes.fold(0., f32::max);
            light = next;
            if most < SETTLED {
                break;
            }
        }
        light
    }

    /// What more comes to a texel straight through these doors, with the light that all is known
    /// to have.
    fn enters(
        &self,
        lit: &Lit,
        weights: &Weights,
        (parts, open, of): (&[(Open, &[Vec3])], Open, u16),
    ) -> Texel {
        let mut sum = if of == 0 {
            lit.through
                .iter()
                .find(|(o, _)| *o == open)
                .map_or_else(Texel::default, |(_, light)| *light)
        } else {
            let key = Key { of, open };
            lit.switched
                .iter()
                .find(|(k, _)| *k == key)
                .map_or_else(Texel::default, |(_, light)| *light)
        };
        for crossing in lit
            .looked
            .crossings
            .iter()
            .filter(|c| c.doors[0].is_some_and(|d| open.has(d)))
        {
            let with = |state: Open| {
                let hit = crossing.hit(state);
                let parts = parts.iter().filter(|(o, _)| o.within(state));
                let new = hit.open.map_or(Vec3::ZERO, |(texel, reflects)| {
                    parts.map(|(_, light)| light[texel as usize]).sum::<Vec3>() * reflects
                });
                if of == 0 {
                    let known = hit.known.iter().filter(|(o, _)| o.within(state));
                    let known = known.map(|(_, light)| *light).sum::<Vec3>();
                    hit.light + known + new
                } else {
                    new
                }
            };
            // More than with each of them alone, which counts what there is with none twice.
            let fewer = open.doors().map(|door| {
                let others = open.doors().find(|d| *d != door);
                with(Open([others, None]))
            });
            let mut more = with(open) - fewer.sum::<Vec3>();
            if open.count() == 2 {
                more += with(Open::NO);
            }
            // The plain look has this of the closed door already.
            if of == 0 {
                let shut = crossing.hits[0].known.iter().filter(|(o, _)| *o == open);
                more -= shut.map(|(_, light)| *light).sum::<Vec3>();
            }
            add(
                &mut sum,
                more,
                weights,
                self.looks[usize::from(crossing.look)],
            );
        }
        sum
    }

    /// The layers of steady light that a texel has through doors, over its light with all closed.
    pub(super) fn through(
        &self,
        lit: &Lit,
        normals: &Normals,
        solved: &Solved,
        shut: &Texel,
    ) -> Parts {
        self.through_of(lit, normals, solved, shut, 0)
    }

    /// The layers of light of style `of` that a texel has through doors, over its closed light.
    pub(super) fn through_of(
        &self,
        lit: &Lit,
        normals: &Normals,
        solved: &Solved,
        shut: &Texel,
        of: u16,
    ) -> Parts {
        if solved.open.is_empty() {
            return Parts::new();
        }
        let weights = self.weights(normals);
        let mut raw = Vec::<(Open, Texel)>::new();
        let paths = lit.paths(of);
        for (open, own) in &solved.open {
            if own.is_empty() && !paths.contains(open) {
                continue;
            }
            let parts = solved.parts(*open);
            // `own` counts in what is seen through the doors, and in what is seen anyway.
            let mut light = self.enters(lit, &weights, (&parts, *open, of));
            if !own.is_empty() {
                for (look, handed) in handed_on(lit, (own, &self.gives), *open, false) {
                    add(&mut light, handed, &weights, self.looks[usize::from(look)]);
                }
            }
            if light.iter().any(|l| *l != Vec3::ZERO) {
                raw.push((*open, light));
            }
        }
        let whole = |open: Open| {
            let parts = raw.iter().filter(|(o, _)| o.within(open));
            level(parts.fold(*shut, |sum, (_, more)| plus(sum, more, 1.)))
        };
        let layer = |(open, _): &(Open, Texel)| {
            let mut light = whole(*open);
            for door in open.doors() {
                let others = open.doors().find(|d| *d != door);
                light = plus(light, &whole(Open([others, None])), -1.);
            }
            if open.count() == 2 {
                light = plus(light, &whole(Open::NO), 1.);
            }
            (Key { of, open: *open }, light)
        };
        raw.iter().map(layer).collect()
    }
}

fn plus(a: Texel, b: &Texel, by: f32) -> Texel {
    std::array::from_fn(|k| a[k] + b[k] * by)
}

/// What new faces hand to a texel of the light they have more with these doors open: by look.
/// `seen`: through the doors too, else only where `enters` does not count it.
fn handed_on<'a>(
    lit: &'a Lit,
    (light, gives): (&'a [Vec3], &'a [Vec3]),
    open: Open,
    seen: bool,
) -> impl Iterator<Item = (u16, Vec3)> + 'a {
    let plain = lit.looked.open.iter().map(move |link| {
        let texel = link.texel();
        (link.look() as u16, light[texel] * gives[texel])
    });
    let crossed = lit.looked.crossings.iter();
    let crossed = crossed.filter(move |c| c.doors[0].is_some_and(|d| open.has(d)));
    let crossed = crossed.map(move |c| {
        let of = |hit: &Handed| hit.open.map_or(Vec3::ZERO, |(t, r)| light[t as usize] * r);
        let beyond = if seen { of(c.hit(open)) } else { Vec3::ZERO };
        (c.look, beyond - of(&c.hits[0]))
    });
    plain.chain(crossed)
}

fn passed(lit: &Lit, light: (&[Vec3], &[Vec3]), open: Open) -> Vec3 {
    handed_on(lit, light, open, true)
        .map(|(_, light)| light)
        .sum()
}

/// A rotating door leaf's open pose(s), for relighting its faces when it swings open.
pub(super) struct RotatingLeaf {
    pub(super) door: u16,
    origin: Vec3,
    /// One rotation for one-way doors, two (+angle, -angle) for two-way doors.
    rotations: [Option<glam::Quat>; 2],
    bounds: crate::geometry::Aabb,
}

impl RotatingLeaf {
    /// All rotating door leaves in `world` that close off light.
    pub(super) fn all(world: &World) -> Vec<Self> {
        let doors = Doors::of(&world.entities);
        let mut leaves = Vec::new();
        for e in &world.entities {
            if e.class() != "func_door_rotating" {
                continue;
            }
            let Some(door) = doors.number(e) else {
                continue;
            };
            let Some(model) = e
                .get("model")
                .and_then(|m| m.strip_prefix('*'))
                .and_then(|m| m.parse::<usize>().ok())
                .and_then(|id| world.brush_models.iter().find(|b| b.id == id))
            else {
                continue;
            };
            let origin = e.origin();
            let bounds = crate::geometry::Aabb {
                min: model.mins + origin,
                max: model.maxs + origin,
            }
            .expanded(0.2);
            let flags = e
                .get("spawnflags")
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let distance = e
                .get("distance")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(90.)
                .to_radians();
            let angle = distance * if flags & 2 != 0 { -1. } else { 1. };
            let axis = if flags & 64 != 0 {
                Vec3::X
            } else if flags & 128 != 0 {
                Vec3::Y
            } else {
                Vec3::Z
            };
            let primary = glam::Quat::from_axis_angle(axis, angle);
            let other = (e.get("opens_away") == Some("1"))
                .then(|| glam::Quat::from_axis_angle(axis, -angle));
            leaves.push(Self {
                door,
                origin,
                rotations: [Some(primary), other],
                bounds,
            });
        }
        leaves
    }

    pub(super) fn contains_surface(&self, surface: &modkit_core::Surface) -> bool {
        !surface.vertices.is_empty()
            && surface.vertices.iter().all(|v| {
                v.position.cmpge(self.bounds.min).all() && v.position.cmple(self.bounds.max).all()
            })
    }
}

impl Gather<'_> {
    /// Adds open-pose lighting deltas for every texel belonging to a rotating door leaf so its
    /// faces smoothly adopt the lighting of the room they swing into when open.
    pub(super) fn apply_open_leaves(
        &self,
        world: &World,
        texels: &[(u32, u16, u16)],
        closed_steady: &[Texel],
        (solved, bounced): (&Solved, &[Circuit]),
        through: &mut [Parts],
    ) {
        let leaves = RotatingLeaf::all(world);
        if leaves.is_empty() {
            return;
        }
        let slot_leaf: Vec<Option<usize>> = self
            .slots
            .iter()
            .map(|slot| {
                let surface = &world.surfaces[slot.surface];
                leaves
                    .iter()
                    .position(|leaf| leaf.contains_surface(surface))
            })
            .collect();
        let leaf_texels: Vec<(usize, usize, u16, u16, usize)> = texels
            .iter()
            .enumerate()
            .filter_map(|(idx, &(n, i, j))| {
                let leaf = slot_leaf[n as usize]?;
                Some((idx, n as usize, i, j, leaf))
            })
            .collect();
        if leaf_texels.is_empty() {
            return;
        }
        let updates = self.crew.each(&leaf_texels, |&(idx, n, i, j, leaf_idx)| {
            let deltas = self.open_leaf_deltas(
                &leaves[leaf_idx],
                &self.slots[n],
                (usize::from(i), usize::from(j)),
                (closed_steady[idx], &through[idx]),
                (solved, bounced),
            );
            (idx, deltas)
        });
        for (idx, deltas) in updates {
            let parts = &mut through[idx];
            for (key, delta) in deltas {
                match parts.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, existing)) => *existing = delta,
                    None => parts.push((key, delta)),
                }
            }
        }
    }

    fn open_leaf_deltas(
        &self,
        leaf: &RotatingLeaf,
        slot: &super::page::Slot,
        at: (usize, usize),
        (closed_steady, closed_parts): (Texel, &Parts),
        (solved, bounced): (&Solved, &[Circuit]),
    ) -> Parts {
        let open_key = Open([Some(leaf.door), None]);
        let mut steady_sum = Texel::default();
        let mut switched_sum: BTreeMap<u16, Texel> = BTreeMap::new();
        let mut count = 0u32;
        for rot in leaf.rotations.into_iter().flatten() {
            let points = self.open(|by| {
                let p = slot.point(at, by);
                leaf.origin + rot * (p - leaf.origin)
            });
            if points.is_empty() {
                continue;
            }
            let normals = slot.normals.map(|v| rot * v);
            let mut lit = self.gather(&points, &normals);
            let mut steady = self.finish(&lit, &normals, &solved.shut);
            for (k, more) in self.through(&lit, &normals, solved, &steady) {
                if k.of == 0 && k.open == open_key {
                    steady = plus(steady, &more, 1.);
                }
            }
            steady_sum = plus(steady_sum, &steady, 1.);
            lit.switched = self.switched(&points, &normals);
            let mut parts = lit.switched.clone();
            self.bounced_switched(&lit, &normals, bounced, &mut parts);
            for (k, val) in parts {
                if k.of >= crate::circuits::FIRST_STYLE
                    && (k.open == Open::NO || k.open == open_key)
                {
                    let entry = switched_sum.entry(k.of).or_default();
                    *entry = plus(*entry, &val, 1.);
                }
            }
            count += 1;
        }
        if count == 0 {
            return Vec::new();
        }
        let inv = 1. / count as f32;
        let open_steady = steady_sum.map(|v| v * inv);
        let mut deltas = Vec::new();
        let steady_delta = plus(open_steady, &closed_steady, -1.);
        if steady_delta[0].abs().max_element() > NONE {
            deltas.push((
                Key {
                    of: 0,
                    open: open_key,
                },
                steady_delta,
            ));
        }
        let mut styles: Vec<u16> = switched_sum.keys().copied().collect();
        for (k, _) in closed_parts {
            if k.of >= crate::circuits::FIRST_STYLE && k.open == Open::NO && !styles.contains(&k.of)
            {
                styles.push(k.of);
            }
        }
        for style in styles {
            let open_val = switched_sum
                .get(&style)
                .map_or_else(Texel::default, |t| t.map(|v| v * inv));
            let closed_val = closed_parts
                .iter()
                .find(|(k, _)| k.of == style && k.open == Open::NO)
                .map_or_else(Texel::default, |(_, t)| *t);
            let delta = plus(open_val, &closed_val, -1.);
            if delta[0].abs().max_element() > NONE {
                deltas.push((
                    Key {
                        of: style,
                        open: open_key,
                    },
                    delta,
                ));
            }
        }
        deltas
    }
}
