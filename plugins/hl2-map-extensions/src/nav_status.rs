//! What the console says of the walk nodes the game added for the files.

use crate::geometry::Aabb;
use glam::Vec3;
use modkit_core::World;
use modkit_core::world_extension::NavAdded;
use std::collections::BTreeMap;

/// The most nodes a listing names.
const LISTED: usize = 40;

/// How many were added, and the rooms that walking does not get to.
pub(crate) fn summary(world: &World, added: &NavAdded) -> String {
    let climbed = added.links.iter().filter(|l| l.climbed).count();
    let mut line = format!(
        "map_ext: {} walk nodes and {} links added, {climbed} of them climbed{}",
        added.nodes.len(),
        added.links.len(),
        if added.done { "" } else { "; still linking" }
    );
    let climbable = by_ladder(added);
    let (mut ladder, mut cut_off) = (Vec::new(), Vec::new());
    for (name, space) in rooms(world) {
        let mut points = world.nav.points.iter().chain(&world.nav.fill);
        let has_points = points.any(|p| holds(space, *p));
        let mut inside = (added.nodes.iter().enumerate()).filter(|(_, (p, _))| holds(space, *p));
        if !has_points || inside.clone().any(|(_, (_, reached))| *reached) {
            continue;
        }
        match inside.any(|(n, _)| climbable[n]) {
            true => ladder.push(name),
            false => cut_off.push(name),
        }
    }
    for (what, names) in [
        ("only a ladder leads to", ladder),
        ("no route reaches", cut_off),
    ] {
        if added.done && !names.is_empty() {
            line += &format!("\nmap_ext: {what} {}", names.join(", "));
        }
    }
    line
}

/// Which added nodes a walker or a climber gets to from those a walker does.
fn by_ladder(added: &NavAdded) -> Vec<bool> {
    let mut reached: Vec<bool> = added.nodes.iter().map(|n| n.1).collect();
    let mut spread = true;
    while spread {
        spread = false;
        for link in added.links.iter().filter(|l| !l.down) {
            let [a, b] = link.ends;
            if let (Some(&from), Some(&to)) = (reached.get(a), reached.get(b)) {
                (reached[a], reached[b]) = (from || to, from || to);
                spread |= from != to;
            }
        }
    }
    reached
}

/// Each room by its name, `building/storey/room`, with the space its brushes take.
fn rooms(world: &World) -> BTreeMap<&str, Aabb> {
    let mut rooms = BTreeMap::<&str, Aabb>::new();
    for part in &world.provenance {
        let mut names = part.path.match_indices('/').skip(2);
        let name = names
            .next()
            .map_or(part.path.as_str(), |(end, _)| &part.path[..end]);
        // Three names, and not a building's facade.
        if name.matches('/').count() != 2 || name.split('/').nth(1) == Some("facades") {
            continue;
        }
        let brushes = world.brushes.get(part.brushes.clone()).unwrap_or_default();
        for space in brushes.iter().filter_map(Aabb::enclosing) {
            let all = rooms.entry(name).or_insert(space);
            *all = Aabb {
                min: all.min.min(space.min),
                max: all.max.max(space.max),
            };
        }
    }
    rooms
}

fn holds(space: Aabb, p: Vec3) -> bool {
    p.cmpge(space.min).all() && p.cmple(space.max).all()
}

/// The added nodes within `radius` of `eye`, nearest first, each with what it is linked to.
pub(crate) fn listing(added: Option<&NavAdded>, (eye, radius): (Vec3, f32)) -> Vec<String> {
    let Some(added) = added else {
        return vec!["map_ext nav: no walk nodes are added to this map".to_owned()];
    };
    let mut near: Vec<_> = (added.nodes.iter().enumerate())
        .map(|(n, (p, reached))| (p.distance(eye), n, *p, *reached))
        .filter(|(distance, ..)| *distance <= radius)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let name = |n: usize| match n.checked_sub(added.nodes.len()) {
        Some(of_map) => format!("map {of_map}"),
        None => n.to_string(),
    };
    let mut lines = vec![format!(
        "map_ext nav: {} added nodes within {radius} units",
        near.len()
    )];
    lines.extend(near.iter().take(LISTED).map(|&(_, n, p, reached)| {
        let links = added.links.iter().filter(|l| l.ends.contains(&n));
        let to: Vec<_> = links
            .map(|l| {
                let [a, b] = l.ends;
                let other = name(if a == n { b } else { a });
                match (l.climbed, l.down) {
                    (true, _) => format!("{other} (climbed)"),
                    (_, true) if a == n => format!("{other} (down to)"),
                    (_, true) => format!("{other} (down from)"),
                    _ => other,
                }
            })
            .collect();
        let cut_off = if reached { "" } else { ", not reached on foot" };
        format!(
            "  {n} at {:.0} {:.0} {:.0}{cut_off}: {}",
            p.x,
            p.y,
            p.z,
            to.join(", ")
        )
    }));
    lines
}
