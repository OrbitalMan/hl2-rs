//! What the looks from a texel end at. They cost most of a bake, and a lamp changes none of them:
//! those of new faces are kept from one bake of a file to the next, in memory alone, and only
//! texels with a look that meets a change look again.

use super::again::CLOSE;
use super::doors::{Crossing, Open};
use super::layers::Circuit;
use super::page::{Normals, Texel};
use super::scene::{Changed, FAR, Scene};
use super::things::Things;
use super::{Counts, Gather, Ray, Slot, add, out, part};
use crate::geometry::Aabb;
use glam::Vec3;
use modkit_core::World;
use std::collections::HashMap;
use std::sync::Arc;

/// Of a look that ended at a new face: which look, and the texel seen.
#[derive(Clone, Copy)]
pub(super) struct Link(u32);

impl Link {
    const TEXELS: u32 = 24;

    fn new(look: usize, texel: u32) -> Self {
        // That many would take 200 MB of pages.
        assert!(texel >> Self::TEXELS == 0, "too many texels");
        Self((look as u32) << Self::TEXELS | texel)
    }
    pub(super) fn look(self) -> usize {
        (self.0 >> Self::TEXELS) as usize
    }
    pub(super) fn texel(self) -> usize {
        (self.0 & ((1 << Self::TEXELS) - 1)) as usize
    }
}
const _: () = assert!(super::LOOKS <= 1 << (32 - Link::TEXELS));

/// What the looks from one texel ended at.
#[derive(Clone, Default)]
pub(super) struct Looked {
    /// The point they start at.
    from: Vec3,
    /// What they bring that is settled, and more of it with doors open.
    pub(super) settled: Texel,
    pub(super) through: Vec<(Open, Texel)>,
    /// Those that ended at a new face.
    pub(super) open: Vec<Link>,
    /// Those that ended at a closed door.
    pub(super) crossings: Vec<Crossing>,
}

impl Gather<'_> {
    /// What the looks that count end at.
    pub(super) fn looked(&self, (points, normals): (&[Vec3], &Normals), counts: &Counts) -> Looked {
        let mut looked = Looked {
            from: points[0],
            ..Looked::default()
        };
        let weights = self.weights(normals);
        for (n, look) in self.looks.iter().enumerate() {
            let ray = (points[0], out(normals[0], *look));
            if !(counts.look)(ray) {
                continue;
            }
            let (handed, door) = self.handed(&self.scene, ray, (Open::NO, counts.trail));
            if handed.light != Vec3::ZERO {
                add(&mut looked.settled, handed.light, &weights, *look);
            }
            let open = handed.open.map(|(texel, _)| Link::new(n, texel));
            looked.open.extend(open);
            for (doors, light) in &handed.known {
                let mut own = Texel::default();
                add(&mut own, *light, &weights, *look);
                part(&mut looked.through, *doors, own);
            }
            looked.crossings.extend(door.map(|door| {
                let past = |open| self.handed(&self.scene, ray, (open, counts.trail));
                Crossing::new(n, handed, door, past)
            }));
        }
        looked
    }
}

/// The looks of a bake's new faces.
pub(super) struct Looks {
    /// What they may end at.
    pub(super) things: Things,
    /// The faces, as sums, with their first texels.
    slots: Vec<(u64, usize)>,
    /// None of a texel inside something solid.
    texels: Vec<Option<Arc<Looked>>>,
    /// What the faces handed on of each circuit's light.
    circuits: Vec<Circuit>,
    /// How many texels of new faces looked again in this bake, and how many faces of the map were
    /// lit again.
    #[cfg(test)]
    pub(super) anew: [usize; 2],
}

impl Looks {
    /// Those still to be looked for.
    pub(super) fn new(world: &World, (scene, slots): (&Scene, &[Slot]), rest: u64) -> Self {
        Self {
            things: scene.things(rest),
            slots: slots
                .iter()
                .map(|s| (s.sum(world, scene), s.first))
                .collect(),
            texels: Vec::new(),
            circuits: Vec::new(),
            #[cfg(test)]
            anew: [0; 2],
        }
    }

    pub(super) fn with(self, texels: Vec<Option<Arc<Looked>>>, circuits: Vec<Circuit>) -> Self {
        Self {
            texels,
            circuits,
            ..self
        }
    }
}

#[cfg(test)]
impl Looks {
    pub(super) fn counted(self, gather: &Gather) -> Self {
        let anew = gather.anew.each_ref();
        Self {
            anew: anew.map(|n| n.load(std::sync::atomic::Ordering::Relaxed)),
            ..self
        }
    }

    /// About the bytes it takes.
    pub(super) fn size(&self) -> usize {
        let of = |looked: &Looked| {
            size_of::<Looked>()
                + size_of_val(&looked.open[..])
                + size_of_val(&looked.through[..])
                + looked.crossings.iter().map(Crossing::size).sum::<usize>()
        };
        let texels = self.texels.iter().flatten();
        texels.map(|looked| of(looked)).sum()
    }
}

/// The looks of the last bake, and what is another since.
pub(super) struct KeptLooks<'a> {
    last: &'a Looks,
    changed: Changed,
    /// The first texel each face had.
    slots: Vec<Option<usize>>,
    /// The place each texel has now, if any is at another.
    moved: Option<Vec<u32>>,
}

impl<'a> KeptLooks<'a> {
    /// `None`: all look again.
    pub(super) fn new(last: &'a Looks, now: &Looks, skybox: Option<Aabb>) -> Option<Self> {
        let apart = now.things.apart(&last.things, skybox)?;
        let moved = (last.slots != now.slots).then(|| {
            let firsts: HashMap<u64, usize> = now.slots.iter().copied().collect();
            let ends = last.slots.iter().skip(1).map(|(_, first)| *first);
            let ends = ends.chain([last.texels.len()]);
            let texels = last.slots.iter().zip(ends).flat_map(|((sum, first), end)| {
                let to = firsts.get(sum).copied();
                (0..end - first).map(move |n| to.map_or(u32::MAX, |to| (to + n) as u32))
            });
            texels.collect()
        });
        let firsts: HashMap<u64, usize> = last.slots.iter().copied().collect();
        Some(Self {
            last,
            changed: Changed::of(apart.all().copied().collect()),
            slots: (now.slots.iter())
                .map(|(sum, _)| firsts.get(sum).copied())
                .collect(),
            moved,
        })
    }

    /// What the faces handed on of circuits, if they see and are all that they were.
    pub(super) fn circuits(&self) -> Option<&'a [Circuit]> {
        let same = self.changed.boxes.is_empty() && self.moved.is_none();
        same.then_some(&self.last.circuits)
    }

    /// What the looks along `ways` from a point of texel `n` of a face end at, if they met
    /// nothing that changed. A door leaf may open, so what is behind one counts too.
    pub(super) fn looked(
        &self,
        scene: &Scene,
        (slot, n): (usize, usize),
        (from, ways): (Vec3, impl Iterator<Item = Vec3>),
    ) -> Option<Arc<Looked>> {
        let looked = self.last.texels.get(self.slots[slot]? + n)?.as_ref()?;
        let changed = &self.changed;
        let close = |b: &Aabb| b.expanded(CLOSE).contains(from);
        if looked.from != from || changed.boxes.iter().any(close) {
            return None;
        }
        // Were something nearer in the way it would be there before and now.
        let meets = |ray: Ray| {
            changed.meets(ray, FAR) && changed.meets(ray, scene.end_past_doors(ray) + 1.)
        };
        let mut ways = ways.map(|way| (from, way));
        if !changed.boxes.is_empty() && ways.any(meets) {
            return None;
        }
        let Some(moved) = &self.moved else {
            return Some(looked.clone());
        };
        let to = |texel: usize| Some(moved[texel]).filter(|to| *to != u32::MAX);
        let open = looked.open.iter();
        let open = open.map(|link| Some(Link::new(link.look(), to(link.texel())?)));
        let crossings = looked.crossings.iter().map(|c| c.moved(to));
        Some(Arc::new(Looked {
            from,
            settled: looked.settled,
            through: looked.through.clone(),
            open: open.collect::<Option<_>>()?,
            crossings: crossings.collect::<Option<_>>()?,
        }))
    }
}
