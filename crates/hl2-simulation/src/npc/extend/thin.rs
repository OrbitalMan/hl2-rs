//! Takes out the fill nodes routes can do without, once everything is linked. A node goes only if
//! its neighbours are linked among themselves or can be, so no two places lose their connection,
//! and only if another near node walks to where it stood and back.

use super::{travel, MOVE_GROUND};
use super::{Extension, GroundConfig, NpcCollisionWorld, Query, Travel, NEAR, REACH};
use crate::ai_hull::HullType;
use crate::npc::graph::ground_link;
use crate::npc::links::down_only;
use glam::Vec3;
use source_assets::navigation::NODE_GROUND;
use std::collections::BTreeSet;

/// The longest link that takes a node's place.
const JOINED: f32 = 2. * NEAR;

impl Extension {
    /// The fill nodes farthest from any other are tried last.
    pub(super) fn order_fill(&mut self) {
        let added = &self.graph.nodes[self.installed.0..];
        let optional: BTreeSet<usize> = self.optional.iter().copied().collect();
        let anchors: Vec<_> = (added.iter().enumerate())
            .filter(|(n, _)| !optional.contains(&(self.installed.0 + n)))
            .map(|(_, node)| node.origin)
            .collect();
        let nodes = &self.graph.nodes;
        let beside = |n: usize| {
            let at = nodes[n].origin;
            let near = anchors.iter().map(|a| a.distance_squared(at));
            near.fold(f32::MAX, f32::min)
        };
        // Taken from the back.
        self.optional
            .sort_by(|&a, &b| beside(b).total_cmp(&beside(a)));
    }

    /// One fill node's turn to go.
    pub(super) fn thin<W: NpcCollisionWorld>(
        &mut self,
        world: &W,
        config: GroundConfig,
        query: Query<'_>,
    ) {
        let Some(node) = self.optional.pop() else {
            return;
        };
        let Some(beside) = self.beside(node) else {
            return;
        };
        let Some(covers) = self.covers_without(world, node, config, query) else {
            return;
        };
        let Some(joins) = self.joins(world, &beside, config, query) else {
            return;
        };
        self.graph
            .links
            .retain(|l| l.source != node && l.destination != node);
        for (a, b) in joins {
            self.link(a, b, MOVE_GROUND);
        }
        self.dropped.extend(covers);
    }

    /// The nodes `node` links to; `None` if a link of it is not walked alike both ways.
    fn beside(&self, node: usize) -> Option<Vec<usize>> {
        let links = self.graph.links.iter();
        links
            .filter(|l| l.source == node || l.destination == node)
            .map(|l| {
                let plain = l.accepted_move_types[0] == MOVE_GROUND;
                plain.then_some(l.source + l.destination - node)
            })
            .collect()
    }

    /// For `node` and each dropped node it stands in for, another near one that walks there and
    /// back; `None` if one of them has none.
    fn covers_without<W: NpcCollisionWorld>(
        &self,
        world: &W,
        node: usize,
        config: GroundConfig,
        query: Query<'_>,
    ) -> Option<Vec<(usize, usize)>> {
        let lost = self.dropped.iter().filter(|&(_, &cover)| cover == node);
        lost.map(|(&n, _)| n)
            .chain([node])
            .map(|lost| {
                let at = self.graph.nodes[lost].origin;
                let mut near: Vec<_> = (self.installed.0..self.graph.nodes.len())
                    .filter(|n| *n != node && !self.dropped.contains_key(n))
                    .filter(|&n| self.graph.nodes[n].node_type == NODE_GROUND)
                    .map(|n| (self.graph.nodes[n].origin, n))
                    .filter(|(p, _)| p.distance_squared(at) < NEAR * NEAR)
                    .collect();
                near.sort_by(|a, b| {
                    let far = |p: Vec3| p.distance_squared(at);
                    far(a.0).total_cmp(&far(b.0))
                });
                let cover = near
                    .into_iter()
                    .find(|&(p, _)| both_ways(world, (at, p), config, query))?;
                Some((lost, cover.1))
            })
            .collect()
    }

    /// The links to add so that all of `beside` stay linked among themselves; `None` if they
    /// cannot be.
    fn joins<W: NpcCollisionWorld>(
        &self,
        world: &W,
        beside: &[usize],
        config: GroundConfig,
        query: Query<'_>,
    ) -> Option<Vec<(usize, usize)>> {
        let among: BTreeSet<(usize, usize)> = (self.graph.links.iter())
            .filter(|l| ground_link(l, HullType::Human) && !down_only(l, HullType::Human))
            .filter(|l| beside.contains(&l.source) && beside.contains(&l.destination))
            .flat_map(|l| [(l.source, l.destination), (l.destination, l.source)])
            .collect();
        let mut apart = beside.to_vec();
        let mut joined: Vec<usize> = apart.pop().into_iter().collect();
        let mut new = Vec::new();
        while !apart.is_empty() {
            // Links there are, before any is tried.
            let linked = |&to: &usize| joined.iter().any(|&from| among.contains(&(from, to)));
            let next = match apart.iter().position(linked) {
                Some(next) => next,
                None => {
                    let (from, next) = self.walked(world, (&joined, &apart), config, query)?;
                    new.push((from, apart[next]));
                    next
                }
            };
            joined.push(apart.swap_remove(next));
        }
        Some(new)
    }

    /// The nearest of `joined` and of `apart` that walk to each other: the node, and the other's
    /// place in `apart`.
    fn walked<W: NpcCollisionWorld>(
        &self,
        world: &W,
        (joined, apart): (&[usize], &[usize]),
        config: GroundConfig,
        query: Query<'_>,
    ) -> Option<(usize, usize)> {
        let mut pairs: Vec<_> = (joined.iter())
            .flat_map(|&from| apart.iter().enumerate().map(move |(n, &to)| (from, n, to)))
            // The map's own nodes keep the links they have.
            .filter(|&(from, _, to)| from >= self.installed.0 || to >= self.installed.0)
            .filter_map(|(from, n, to)| {
                let (a, b) = (self.stand(from)?, self.stand(to)?);
                let fits = a.distance(b) < JOINED && (a.z - b.z).abs() < REACH;
                fits.then_some((a.distance(b), from, n, a, b))
            })
            .collect();
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        pairs.into_iter().find_map(|(_, from, n, a, b)| {
            both_ways(world, (a, b), config, query).then_some((from, n))
        })
    }

    /// Takes the dropped nodes out of the graph.
    pub(super) fn compact(&mut self) {
        let mut kept = 0;
        let index: Vec<usize> = (0..self.graph.nodes.len())
            .map(|n| {
                let at = kept;
                kept += usize::from(!self.dropped.contains_key(&n));
                at
            })
            .collect();
        let mut n = 0;
        self.graph.nodes.retain(|_| {
            n += 1;
            !self.dropped.contains_key(&(n - 1))
        });
        let mut n = 0;
        self.graph.hammer_ids.retain(|_| {
            n += 1;
            !self.dropped.contains_key(&(n - 1))
        });
        for link in &mut self.graph.links {
            (link.source, link.destination) = (index[link.source], index[link.destination]);
        }
        self.heads = self.heads.iter().map(|&n| index[n]).collect();
        self.dropped.clear();
    }
}

fn both_ways<W: NpcCollisionWorld>(
    world: &W,
    (a, b): (Vec3, Vec3),
    config: GroundConfig,
    query: Query<'_>,
) -> bool {
    let ends = if a.z <= b.z { (a, b) } else { (b, a) };
    travel(world, ends, config, query) == Travel::Both
}
