//! The world as it was before an edit, as far as that is known.

use super::super::things::{Thing, added};
use super::super::tree::Tree;
use super::{OPAQUE, Scene, Solid};
use crate::geometry::Aabb;
use glam::Vec3;

/// A scene of before, and whether all that is gone since is in it as it was.
pub(in super::super) struct Then<'a> {
    pub(in super::super) scene: Scene<'a>,
    pub(in super::super) whole: bool,
}

impl<'a> Scene<'a> {
    /// This scene without the solid things that `come` with the edit, in the order of `things`,
    /// and with those that are `gone`. Of these only the sum and the room is known: they fill it.
    pub(in super::super) fn as_it_was(&self, come: &[bool], gone: &[Thing]) -> Then<'a> {
        let (solids, leaves) = come.split_at(self.solids.len());
        let mut scene = self.clone();
        keep(&mut scene.solids, solids);
        keep(&mut scene.solid_boxes, solids);
        keep(&mut scene.leaves, leaves);
        let mut whole = true;
        for (sum, room) in gone {
            let solid = Solid::filling(room);
            whole &= solid
                .as_ref()
                .is_some_and(|own| added(own.thing(None)) == *sum);
            if let Some(solid) = solid {
                scene.solids.push(solid);
                scene.solid_boxes.push(*room);
            }
        }
        scene.solid_tree = Tree::new(&scene.solid_boxes);
        Then { scene, whole }
    }
}

/// Lets go of the ones that `come`.
fn keep<T>(all: &mut Vec<T>, come: &[bool]) {
    let mut come = come.iter();
    all.retain(|_| !come.next().expect("one for each"));
}

impl Solid {
    /// A brush that fills the box it is found by.
    fn filling(room: &Aabb) -> Option<Self> {
        // Its own corners, without what the box has more and what rounding made of them.
        let even = |p: Vec3| {
            let near = (p * 64.).round() / 64.;
            Vec3::select((near - p).abs().cmplt(Vec3::splat(0.01)), near, p)
        };
        let inner = room.expanded(-Self::MORE);
        let inner = Aabb {
            min: even(inner.min),
            max: even(inner.max),
        };
        Some(Self::new(&inner.brush(OPAQUE), &[], Vec3::ZERO)?.0)
    }
}
