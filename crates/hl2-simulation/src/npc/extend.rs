//! Walk points and ladders of added space, linked into a copy of the map's node graph a few at a time, as
//! the engine links a map's hand-placed nodes (Source SDK `game/server/ai_networkmanager.cpp`).
//! The map's own nodes and links keep their places at the start, so what counts them still
//! holds, and a route that neither starts nor ends near added space uses the map's graph.

use super::links::{down_only, MOVE_ADDED_CLIMB, MOVE_DOWN_ONLY, MOVE_GROUND};
use super::{Controller, GoalState, STALE_RECHECK_TIME};
use crate::ai_hull::HullType;
use crate::npc_probe::{self, GroundConfig, NpcCollisionWorld, Query};
use glam::Vec3;

mod thin;
use modkit_core::world_extension::{NavAdded, NavLadder, NavLink, NavSpace};
use source_assets::navigation::{Graph, Link, Node, NODE_CLIMB, NODE_GROUND};

/// Points dropped to the ground and links tried in one movement tick.
const POINTS_PER_TICK: usize = 8;
const PROBES_PER_TICK: usize = 6;
/// Fill nodes tried for removal in one tick.
const THIN_PER_TICK: usize = 2;
/// Added nodes closer than this are not both kept.
const APART: f32 = 24.;
/// The longest link between added nodes, and from one to a node of the map.
const REACH: f32 = 112.;
const TO_MAP: f32 = 220.;
/// Links tried from one added node, nearest first.
const NEIGHBORS: usize = 6;
/// A route this close to an added node may use them.
const NEAR: f32 = 96.;
/// Ends this far apart in height make a link one that goes up.
const RISES: f32 = 4.;
/// How far off a node a walker may be when it starts up a link from it.
const MARGIN: f32 = 12.;
/// How far a point is dropped to find the ground, and lifted to start.
const DROP: f32 = 24.;
const LIFT: f32 = 18.;

/// Hulls no larger than the human one that links are tried with: human, small centred, tiny and
/// tiny centred.
const HULLS: [usize; 4] = [0, 1, 3, 6];

pub(super) struct Extension {
    pub(super) graph: Graph,
    /// How many nodes and links are the map's.
    installed: (usize, usize),
    /// Nodes at the head of a ladder: nobody stands there, they are only climbed through.
    heads: std::collections::BTreeSet<usize>,
    /// Points still to drop to the ground, then pairs still to try.
    points: Vec<Vec3>,
    fill: Vec<Vec3>,
    pairs: Option<Vec<(usize, usize)>>,
    /// Nodes of fill points not tried for removal yet, and those removed, each with the node that
    /// routes from there use instead.
    optional: Vec<usize>,
    dropped: std::collections::BTreeMap<usize, usize>,
}

impl Extension {
    fn new(installed: Option<&Graph>, space: &NavSpace) -> Self {
        let graph = installed.cloned().unwrap_or_else(|| Graph {
            version: 37,
            map_revision: 0,
            nodes: Vec::new(),
            links: Vec::new(),
            hammer_ids: Vec::new(),
            trailing_bytes: Vec::new(),
        });
        let mut points = space.points.clone();
        points.reverse();
        let mut fill = space.fill.clone();
        fill.reverse();
        let mut extension = Self {
            installed: (graph.nodes.len(), graph.links.len()),
            graph,
            points,
            fill,
            pairs: None,
            optional: Vec::new(),
            dropped: Default::default(),
            heads: Default::default(),
        };
        space.ladders.iter().for_each(|l| extension.ladder(l));
        extension
    }
    /// A climb node at the foot, the head and the way off, climbed between in that order.
    fn ladder(&mut self, ladder: &NavLadder) {
        let first = self.graph.nodes.len();
        let (sin, cos) = ladder.yaw.to_radians().sin_cos();
        // A climb node marks the ladder: its hull stands back from it (`graph::climb_origin`).
        let shift = Vec3::new(cos, sin, 0.) * super::graph::climb_shift(HullType::Human);
        for stand in [ladder.foot, ladder.head, ladder.exit] {
            self.push(stand + shift, ladder.yaw, NODE_CLIMB);
        }
        self.heads.insert(first + 1);
        for (a, b) in [(first, first + 1), (first + 1, first + 2)] {
            self.link(a, b, MOVE_ADDED_CLIMB);
        }
    }
    fn push(&mut self, origin: Vec3, yaw: f32, node_type: u8) {
        self.graph.nodes.push(Node {
            origin,
            yaw,
            hull_z_offsets: [0.; 10],
            node_type,
            info: 0,
            zone: 0,
        });
        self.graph.hammer_ids.push(-1);
    }
    fn link(&mut self, source: usize, destination: usize, moves: u8) {
        let mut accepted = [0; 10];
        for hull in HULLS {
            accepted[hull] = moves;
        }
        self.graph.links.push(Link {
            source,
            destination,
            accepted_move_types: accepted,
        });
    }
    /// Where a character stands at a node, ladders' ends among them.
    fn stand(&self, node: usize) -> Option<Vec3> {
        super::graph::route_feet(&self.graph, node, HullType::Human, true)
    }
    /// Whether a route from or to `point` may use the added nodes.
    pub(super) fn covers(&self, point: Vec3) -> bool {
        let added = &self.graph.nodes[self.installed.0..];
        added
            .iter()
            .any(|n| n.origin.distance_squared(point) < NEAR * NEAR)
    }
    /// Whether routes may use it: until then its nodes may still change places.
    pub(super) fn done(&self) -> bool {
        let placed = self.points.is_empty() && self.fill.is_empty();
        placed && self.pairs.as_ref().is_some_and(Vec::is_empty) && self.optional.is_empty()
    }
    fn added(&self) -> (usize, usize) {
        (
            self.graph.nodes.len() - self.installed.0,
            self.graph.links.len() - self.installed.1,
        )
    }
    fn listed(&self) -> NavAdded {
        let count = self.graph.nodes.len();
        let first = self.installed.0;
        // Reached: there is a way to it from the map's graph, and one back.
        let (mut from, mut to) = (vec![Vec::new(); count], vec![Vec::new(); count]);
        let ground = self.graph.links.iter();
        for link in ground.filter(|l| super::graph::ground_link(l, HullType::Human)) {
            let (a, b) = (link.source, link.destination);
            from[a].push(b);
            to[b].push(a);
            if !down_only(link, HullType::Human) {
                from[b].push(a);
                to[a].push(b);
            }
        }
        let flood = |beside: &[Vec<usize>]| {
            let mut reached: Vec<bool> = (0..count).map(|n| n < first).collect();
            let mut open: Vec<usize> = (0..first).collect();
            while let Some(from) = open.pop() {
                for &to in &beside[from] {
                    if !std::mem::replace(&mut reached[to], true) {
                        open.push(to);
                    }
                }
            }
            reached
        };
        let (there, back) = (flood(&from), flood(&to));
        let nodes = (first..count)
            .filter_map(|n| Some((self.stand(n)?, there[n] && back[n])))
            .collect();
        // Added nodes are numbered from none, the map's after them.
        let place = |n: usize| match n.checked_sub(first) {
            Some(added) => added,
            None => count - first + n,
        };
        let links = self.graph.links[self.installed.1..].iter().map(|l| {
            let climbed = l.accepted_move_types[0] & MOVE_ADDED_CLIMB != 0;
            let down = down_only(l, HullType::Human);
            NavLink {
                ends: [place(l.source), place(l.destination)],
                climbed,
                down,
            }
        });
        NavAdded {
            nodes,
            links: links.collect(),
            done: self.done(),
        }
    }
    /// Drops a point to the ground and makes it a node if a character fits there; an `optional`
    /// one may be taken out again.
    fn place<W: NpcCollisionWorld>(
        &mut self,
        world: &W,
        (point, optional): (Vec3, bool),
        config: GroundConfig,
        query: Query<'_>,
    ) {
        let top = point + Vec3::Z * LIFT;
        let down = top - Vec3::Z * (LIFT + DROP);
        let hit = world.npc_trace_hull(top, down, config.hull, query).trace;
        if hit.start_solid || hit.fraction == 1. {
            return;
        }
        let feet = top.lerp(down, hit.fraction);
        let crowded = self.graph.nodes[self.installed.0..]
            .iter()
            .any(|n| n.node_type == NODE_GROUND && n.origin.distance_squared(feet) < APART * APART);
        if crowded || !npc_probe::stand(world, feet, config, query) {
            return;
        }
        if optional {
            self.optional.push(self.graph.nodes.len());
        }
        self.push(feet, 0., NODE_GROUND);
    }
    /// The pairs to try: each added node with its nearest neighbours, added or of the map.
    fn candidates(&self) -> Vec<(usize, usize)> {
        let nodes = &self.graph.nodes;
        let first = self.installed.0;
        let mut pairs = std::collections::BTreeSet::new();
        for (a, node) in nodes.iter().enumerate().skip(first) {
            if self.heads.contains(&a) {
                continue;
            }
            let Some(here) = self.stand(a) else {
                continue;
            };
            // Between two ends of ladders there is only climbing.
            let climbs = node.node_type == NODE_CLIMB;
            let mut near: Vec<_> = nodes
                .iter()
                .enumerate()
                .filter(|&(b, other)| {
                    let both = climbs && other.node_type == NODE_CLIMB;
                    b != a && !both && !self.heads.contains(&b)
                })
                .filter_map(|(b, _)| {
                    // The map's own ladders are left to its links.
                    let feet = match b < first {
                        true => super::graph::node_feet(&self.graph, b, HullType::Human)?,
                        false => self.stand(b)?,
                    };
                    let reach = if b < first { TO_MAP } else { REACH };
                    let distance = feet.distance(here);
                    let rise = (feet.z - here.z).abs();
                    (distance < reach && rise < REACH).then_some((b, distance))
                })
                .collect();
            near.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            // The nearest node of the map has a place beside them, so that they join it.
            let of_map = near.iter().skip(NEIGHBORS).find(|(b, _)| *b < first);
            let of_map = of_map.filter(|_| near.iter().take(NEIGHBORS).all(|(b, _)| *b >= first));
            let chosen = near.iter().take(NEIGHBORS).chain(of_map);
            pairs.extend(chosen.map(|&(b, _)| (a.min(b), a.max(b))));
        }
        pairs.into_iter().rev().collect()
    }
    fn try_link<W: NpcCollisionWorld>(
        &mut self,
        world: &W,
        config: GroundConfig,
        query: Query<'_>,
    ) {
        let Some((a, b)) = self.pairs.as_mut().and_then(Vec::pop) else {
            return;
        };
        let (Some(from), Some(to)) = (self.stand(a), self.stand(b)) else {
            return;
        };
        let (low, high, a, b) = match from.z <= to.z {
            true => (from, to, a, b),
            false => (to, from, b, a),
        };
        match travel(world, (low, high), config, query) {
            Travel::Both => self.link(a, b, MOVE_GROUND),
            // From the higher end to the lower.
            Travel::Down => self.link(b, a, MOVE_GROUND | MOVE_DOWN_ONLY),
            Travel::Neither => {}
        }
    }
    fn step<W: NpcCollisionWorld>(&mut self, world: &W, doors: &[usize]) {
        if self.done() {
            return;
        }
        let config = GroundConfig {
            hull: HullType::Human.bounds(),
            step_height: LIFT,
            step_down_multiplier: 1.,
        };
        // A door and what hangs on it do not stand in a link: NPCs open the doors on their routes.
        let query = Query {
            contents_mask: npc_probe::NPC_BRUSH_ONLY_MASK,
            excluded_entities: doors,
            ..Default::default()
        };
        if !self.points.is_empty() {
            for _ in 0..POINTS_PER_TICK {
                if let Some(point) = self.points.pop() {
                    self.place(world, (point, false), config, query);
                }
            }
        } else if !self.fill.is_empty() {
            for _ in 0..POINTS_PER_TICK {
                if let Some(point) = self.fill.pop() {
                    self.place(world, (point, true), config, query);
                }
            }
        } else if self.pairs.is_none() {
            self.order_fill();
            self.pairs = Some(self.candidates());
        } else if self.pairs.as_ref().is_some_and(|p| !p.is_empty()) {
            (0..PROBES_PER_TICK).for_each(|_| self.try_link(world, config, query));
        } else {
            (0..THIN_PER_TICK).for_each(|_| self.thin(world, config, query));
            if self.optional.is_empty() {
                self.compact();
            }
        }
    }
}

/// How a link between a lower and a higher place is walked.
#[derive(PartialEq)]
enum Travel {
    Both,
    /// From the higher one only.
    Down,
    Neither,
}

fn travel<W: NpcCollisionWorld>(
    world: &W,
    (low, high): (Vec3, Vec3),
    config: GroundConfig,
    query: Query<'_>,
) -> Travel {
    let walks = |from, to| walks(world, (from, to), config, query);
    let level = high.z - low.z <= RISES;
    let down = walks(high, low);
    let up = (level && down) || walks(low, high);
    if !up && !down {
        Travel::Neither
    } else if !level && down && !(up && climbs(world, (low, high), config, query)) {
        Travel::Down
    } else {
        Travel::Both
    }
}

/// A ground move from `from` ends at `to`.
fn walks<W: NpcCollisionWorld>(
    world: &W,
    (from, to): (Vec3, Vec3),
    config: GroundConfig,
    query: Query<'_>,
) -> bool {
    let moved = npc_probe::ground_move(world, from, to, config, query);
    moved.completed && moved.end.distance(to) <= 1.
}

/// The way up is there for a walker that does not start exactly on the lower node: from the
/// places either side of the link where one fits no higher, a ground move still gets to `high`.
/// A stair climbed from its side is over a step high a tread lower.
fn climbs<W: NpcCollisionWorld>(
    world: &W,
    (low, high): (Vec3, Vec3),
    config: GroundConfig,
    query: Query<'_>,
) -> bool {
    let along = ((high - low) * Vec3::new(1., 1., 0.)).normalize_or_zero();
    let across = along.cross(Vec3::Z) * MARGIN;
    [across, -across].iter().all(|&side| {
        let Some(start) = npc_probe::floor_point(world, low + side, config, query) else {
            return true;
        };
        // A higher place beside it is not on the way up from it.
        let lower = (low.z - config.step_height..=low.z + 1.).contains(&start.z);
        !lower
            || !npc_probe::fits(world, start, config.hull, query)
            || !npc_probe::stand(world, start, config, query)
            || walks(world, (start, high), config, query)
    })
}

impl Controller {
    /// Takes the walk points and ladders of added space, in place of those before; none drops
    /// them.
    pub fn set_nav_space(&mut self, space: &NavSpace) {
        let installed = self.graph.as_ref();
        let counts = installed.map_or((0, 0), |g| (g.nodes.len(), g.links.len()));
        let had = self.extension.is_some();
        self.extension = (!space.is_empty()).then(|| Extension::new(installed, space));
        if !had {
            return;
        }
        // Node and link numbers past the map's own now name something else.
        self.stale.retain(|&link, _| link < counts.1);
        for goal in self.goals.values_mut() {
            let gone = goal.route.nodes.iter().any(|&node| node >= counts.0);
            if gone && goal.state == GoalState::Moving {
                goal.link.replan = true;
                goal.retry_time = STALE_RECHECK_TIME as f32;
            }
        }
    }
    /// Added nodes and links so far, and whether all are tried.
    pub fn nav_extension(&self) -> Option<((usize, usize), bool)> {
        self.extension.as_ref().map(|e| (e.added(), e.done()))
    }
    /// What was added to the map's node graph; none for a map as installed.
    pub fn nav_added(&self) -> Option<NavAdded> {
        self.extension.as_ref().map(Extension::listed)
    }
    /// Before the goals move: the clock, a few more links, and the updates that waited.
    pub(super) fn advance<W: NpcCollisionWorld>(
        &mut self,
        world: &W,
        dt: f32,
    ) -> Vec<super::MoveUpdate> {
        if dt.is_finite() && dt > 0. {
            self.clock += f64::from(dt);
        }
        self.extend_graph(world);
        std::mem::take(&mut self.pending)
    }
    fn extend_graph<W: NpcCollisionWorld>(&mut self, world: &W) {
        if let Some(extension) = self.extension.as_mut() {
            let doors: Vec<usize> = self.doors.union(&self.door_parts).copied().collect();
            extension.step(world, &doors);
        }
    }
}

#[cfg(test)]
mod tests;
