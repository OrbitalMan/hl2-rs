//! Boxes in a tree, to find those that a ray or another shape meets.

use crate::geometry::Aabb;
use glam::Vec3;

/// Boxes in a tree, for rays.
pub(super) struct Tree {
    nodes: Vec<Node>,
    order: Vec<u32>,
}

struct Node {
    bounds: Aabb,
    /// Its two children, or the span of `order` it holds.
    span: (u32, u32),
    leaf: bool,
}

impl Tree {
    pub(super) fn new(boxes: &[Aabb]) -> Self {
        let mut tree = Self {
            nodes: Vec::new(),
            order: (0..boxes.len() as u32).collect(),
        };
        if !boxes.is_empty() {
            let mut order = std::mem::take(&mut tree.order);
            tree.split(boxes, &mut order, 0);
            tree.order = order;
        }
        tree
    }

    fn split(&mut self, boxes: &[Aabb], order: &mut [u32], first: u32) -> u32 {
        let bounds = order.iter().map(|&i| boxes[i as usize]);
        let bounds = bounds.reduce(union).expect("a box");
        let me = self.nodes.len();
        let end = first + order.len() as u32;
        self.nodes.push(Node {
            bounds,
            span: (first, end),
            leaf: true,
        });
        if order.len() > 4 {
            let half = cut(boxes, order);
            let (low, high) = order.split_at_mut(half);
            let low = self.split(boxes, low, first);
            let high = self.split(boxes, high, first + half as u32);
            self.nodes[me].span = (low, high);
            self.nodes[me].leaf = false;
        }
        me as u32
    }

    /// Whether any box passes `test`, which one that holds such a box has to pass too.
    pub(super) fn any(&self, boxes: &[Aabb], test: impl Fn(Aabb) -> bool) -> bool {
        let mut stack = Vec::with_capacity(64);
        stack.extend((!self.nodes.is_empty()).then_some(0));
        while let Some(node) = stack.pop() {
            let node = &self.nodes[node as usize];
            let (a, b) = node.span;
            if !test(node.bounds) {
                continue;
            }
            if !node.leaf {
                stack.extend([a, b]);
            } else if (self.order[a as usize..b as usize].iter()).any(|&i| test(boxes[i as usize]))
            {
                return true;
            }
        }
        false
    }

    /// Offers `visit` every box the ray enters before `limit`, which it returns anew.
    pub(super) fn ray(
        &self,
        (from, along): (Vec3, Vec3),
        mut limit: f32,
        mut visit: impl FnMut(usize, f32) -> f32,
    ) {
        let enters = |node: u32, limit: f32| {
            let bounds = self.nodes[node as usize].bounds;
            bounds.ray_entry(from, along, limit)
        };
        let mut stack = Vec::with_capacity(64);
        if !self.nodes.is_empty() && enters(0, limit).is_some() {
            stack.push((0, 0.));
        }
        while let Some((node, at)) = stack.pop() {
            if at > limit {
                continue;
            }
            let node = &self.nodes[node as usize];
            if node.leaf {
                for &i in &self.order[node.span.0 as usize..node.span.1 as usize] {
                    limit = visit(i as usize, limit);
                }
                continue;
            }
            let (a, b) = node.span;
            let mut next = [(a, enters(a, limit)), (b, enters(b, limit))];
            // The nearer one comes off the stack first.
            if next[0].1 < next[1].1 {
                next.swap(0, 1);
            }
            for (child, at) in next {
                stack.extend(at.map(|at| (child, at)));
            }
        }
    }
}

/// Sorts boxes along the axis and returns the place to part them where rays will meet the fewest:
/// the least surface times boxes on both sides.
fn cut(boxes: &[Aabb], order: &mut [u32]) -> usize {
    let sort = |order: &mut [u32], axis: usize| {
        let middle = |i: u32| boxes[i as usize].min[axis] + boxes[i as usize].max[axis];
        order.sort_unstable_by(|&a, &b| middle(a).total_cmp(&middle(b)).then(a.cmp(&b)));
    };
    let surface = |b: Aabb| {
        let size = b.max - b.min;
        size.x * size.y + size.y * size.z + size.z * size.x
    };
    let mut best = (f32::MAX, 0, order.len() / 2);
    for axis in 0..3 {
        sort(order, axis);
        let sides = |ids: &mut dyn Iterator<Item = &u32>| -> Vec<f32> {
            let grown = ids.scan(None, |all: &mut Option<Aabb>, &i| {
                let b = boxes[i as usize];
                let b = all.map_or(b, |a| union(a, b));
                *all = Some(b);
                Some(surface(b))
            });
            grown.collect()
        };
        let (low, high) = (sides(&mut order.iter()), sides(&mut order.iter().rev()));
        for at in 1..order.len() {
            let rest = order.len() - at;
            // Boxes in one place part in the middle.
            let uneven = 1. + 1e-3 * (at.abs_diff(rest) as f32 / order.len() as f32);
            let cost = (low[at - 1] * at as f32 + high[rest - 1] * rest as f32) * uneven;
            if cost < best.0 {
                best = (cost, axis, at);
            }
        }
    }
    sort(order, best.1);
    best.2
}

fn union(a: Aabb, b: Aabb) -> Aabb {
    Aabb {
        min: a.min.min(b.min),
        max: a.max.max(b.max),
    }
}
