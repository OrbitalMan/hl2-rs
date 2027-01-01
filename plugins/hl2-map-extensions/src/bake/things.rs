//! What a bake's light was made from, each thing as a sum with its place, and where two bakes
//! are not made from the same. All that is kept of a bake asks here what is another since.

use super::inputs::Sum;
use super::packed::{Packed, fields};
use super::scene::Changed;
use crate::geometry::Aabb;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

fields!(Aabb { min, max });

/// Something light may meet or come from: what it is, as a sum, and where.
pub(super) type Thing = (u64, Aabb);

/// All that light meets. The lamps are not among it: what each of them reaches is known.
#[derive(Default, PartialEq)]
pub(super) struct Things {
    /// What has no place, or reaches everywhere (`inputs::rest`).
    pub(super) rest: u64,
    /// What stops light.
    pub(super) solid: Vec<Thing>,
    /// The faces that hand light on, those of the map with their light.
    pub(super) faces: Vec<Thing>,
}
fields!(Things { rest, solid, faces });

/// Where two bakes have other things.
pub(super) struct Apart {
    pub(super) solid: Vec<Aabb>,
    pub(super) faces: Vec<Aabb>,
}

impl Things {
    /// These with those there were `before` the file, and with what the file changes.
    pub(super) fn with(&self, before: &Self, changed: &Changed) -> Self {
        let changes = changed.boxes.iter().map(|b| {
            let mut sum = Sum::default();
            [b.min, b.max].into_iter().for_each(|p| sum.place(p));
            (sum.finish(), *b)
        });
        let mut solid = both(&self.solid, &before.solid);
        solid.extend(changes);
        Self {
            rest: self.rest,
            solid,
            faces: both(&self.faces, &before.faces),
        }
    }

    /// Where these are not those of the `last` bake. `None`: that may show anywhere. `skybox` is
    /// the space of the 3D skybox, which stands in the way of the sun everywhere.
    pub(super) fn apart(&self, last: &Self, skybox: Option<Aabb>) -> Option<Apart> {
        let apart = Apart {
            solid: others(&self.solid, &last.solid),
            faces: others(&self.faces, &last.faces),
        };
        let far = |b: &Aabb| skybox.is_some_and(|space| space.touches(*b));
        let anywhere = self.rest != last.rest || apart.all().any(far);
        (!anywhere).then_some(apart)
    }
}

impl Apart {
    pub(super) fn all(&self) -> impl Iterator<Item = &Aabb> {
        self.solid.iter().chain(&self.faces)
    }
}

/// What is in the one, in the other or in both, each once with how often it is there.
fn both(now: &[Thing], before: &[Thing]) -> Vec<Thing> {
    let mut all = HashMap::<u64, (Aabb, [u32; 2])>::new();
    for (n, things) in [now, before].into_iter().enumerate() {
        for (sum, place) in things {
            all.entry(*sum).or_insert((*place, [0; 2])).1[n] += 1;
        }
    }
    let counted = |(sum, (place, often)): (u64, (Aabb, [u32; 2]))| {
        (Sum::of(|all| (sum, often).hash(all)), place)
    };
    let mut all: Vec<Thing> = all.into_iter().map(counted).collect();
    all.sort_by_key(|(sum, _)| *sum);
    all
}

/// The places of what is in one of two lists alone, or more often than in the other.
fn others(a: &[Thing], b: &[Thing]) -> Vec<Aabb> {
    let mut left = HashMap::<u64, i64>::new();
    a.iter()
        .for_each(|(sum, _)| *left.entry(*sum).or_default() += 1);
    b.iter()
        .for_each(|(sum, _)| *left.entry(*sum).or_default() -= 1);
    left.retain(|_, more| *more != 0);
    let mut known = HashSet::new();
    let others = a.iter().chain(b);
    let others = others.filter(|(sum, _)| left.contains_key(sum) && known.insert(*sum));
    others.map(|(_, place)| *place).collect()
}

/// What is in one of two lists alone, or more often than in the other: for a few.
pub(super) fn alone<T: Clone + PartialEq>(a: &[T], b: &[T]) -> Vec<T> {
    let (mut alone, mut left) = (Vec::new(), b.to_vec());
    for one in a {
        match left.iter().position(|other| other == one) {
            Some(n) => drop(left.swap_remove(n)),
            None => alone.push(one.clone()),
        }
    }
    alone.extend(left);
    alone
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn one_of_two_alike_that_goes_is_a_change() {
        assert_eq!(alone(&[5, 5, 6], &[5, 6]), [5]);
        assert_eq!(alone(&[6, 5], &[5, 6, 6]), [6]);
        let place = |x: f32| Aabb {
            min: Vec3::splat(x),
            max: Vec3::splat(x + 1.),
        };
        let all = |sums: &[u64]| Things {
            faces: sums.iter().map(|n| (*n, place(*n as f32))).collect(),
            ..Things::default()
        };
        let apart = |a: &Things, b: &Things| a.apart(b, None).unwrap().faces;
        assert_eq!(apart(&all(&[5, 5, 6]), &all(&[6, 5])), [place(5.)]);
        assert_eq!(apart(&all(&[6]), &all(&[6, 7])), [place(7.)]);
        // In both worlds or in one of them alone is not the same either.
        let changed = Changed::of(Vec::new());
        let with = |now: &[u64], before: &[u64]| all(now).with(&all(before), &changed);
        assert!(!apart(&with(&[5], &[5]), &with(&[5], &[])).is_empty());
        assert!(!apart(&with(&[5], &[]), &with(&[], &[5])).is_empty());
        assert!(!apart(&with(&[5, 5], &[5]), &with(&[5], &[5])).is_empty());
        assert!(apart(&with(&[5, 6], &[5]), &with(&[6, 5], &[5])).is_empty());
    }
}
