//! Crosshair lighting and shadow tracer (`debug_light`): detects sky leaks, direct light sources,
//! and upwind projected shadow casters from core `World` data alone.

use super::{Camera, segment};
use glam::{Vec2, Vec3};
use hl2_map_edit::{geometry::Aabb, sky};
use hl2_simulation::shadows::ShadowControl;
use modkit_core::lighting::{EmitType, WorldLight};
use modkit_core::{Brush, Entity, World};

/// Solid, opaque and moveable contents stop light (`MASK_OPAQUE`).
const OPAQUE: u32 = 0x4081;
const SKY_SAMPLES: usize = 128;
const MAX_SKY_RAYS: usize = 24;
const MAX_LIGHT_RAYS: usize = 12;
const MAX_SHADOW_RAYS: usize = 8;
const FAR: f32 = 8192.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RayKind {
    SkyLeak,
    LightHit,
    ShadowCaster,
    Cubemap,
}

#[derive(Clone, Debug)]
pub struct ProbeRay {
    pub from: Vec3,
    pub to: Vec3,
    pub kind: RayKind,
    pub label: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LightProbe {
    pub hit: Vec3,
    pub normal: Vec3,
    pub material: String,
    pub brush: usize,
    pub sky_hits: usize,
    pub sky_samples: usize,
    pub rays: Vec<ProbeRay>,
    pub lines: Vec<String>,
}

impl LightProbe {
    /// Its lines for the panel of what is under the crosshair.
    pub fn details(&self) -> super::Details {
        super::Details {
            shape: super::Shape::Brush(self.brush),
            lines: self.lines.iter().map(|l| l.trim().to_owned()).collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProbeLine {
    pub ends: [Vec2; 2],
    pub kind: RayKind,
}

#[derive(Clone, Debug)]
pub struct ProbeLabel {
    pub at: Vec2,
    pub text: String,
    pub kind: RayKind,
}

struct SolidBrush {
    index: usize,
    bounds: Aabb,
    sides: Vec<(Vec3, f32, bool, String)>,
}

struct Hit {
    t: f32,
    normal: Vec3,
    is_sky: bool,
    material: String,
    brush: usize,
}

impl SolidBrush {
    fn from_world(world: &World) -> Vec<Self> {
        world
            .brushes
            .iter()
            .enumerate()
            .filter_map(|(i, brush)| Self::new(i, brush, world.brush_side_materials.get(i)))
            .collect()
    }

    fn new(index: usize, brush: &Brush, mats: Option<&Vec<String>>) -> Option<Self> {
        if brush.contents & OPAQUE == 0 {
            return None;
        }
        let bounds = Aabb::enclosing(brush).filter(|b| !b.is_empty())?;
        let sides = brush
            .planes
            .iter()
            .enumerate()
            .map(|(s, p)| {
                let mat = mats.and_then(|m| m.get(s)).cloned().unwrap_or_default();
                let is_sky = sky::is_sky(&mat);
                (p.normal, p.distance, is_sky, mat)
            })
            .collect();
        Some(Self {
            index,
            bounds: bounds.expanded(0.1),
            sides,
        })
    }

    fn entry(&self, from: Vec3, along: Vec3, limit: f32) -> Option<Hit> {
        self.bounds.ray_entry(from, along, limit)?;
        let (mut enter, mut exit) = (f32::NEG_INFINITY, limit);
        let mut hit_side = None;
        for (idx, (normal, dist, ..)) in self.sides.iter().enumerate() {
            let (gap, speed) = (normal.dot(from) - dist, normal.dot(along));
            if speed.abs() < 1e-7 {
                if gap > 0. {
                    return None;
                }
                continue;
            }
            let t = -gap / speed;
            if speed < 0. {
                if t > enter {
                    enter = t;
                    hit_side = Some(idx);
                }
            } else {
                exit = exit.min(t);
            }
        }
        let idx = hit_side.filter(|_| enter >= 0. && enter < exit)?;
        let (normal, _, is_sky, mat) = &self.sides[idx];
        Some(Hit {
            t: enter,
            normal: *normal,
            is_sky: *is_sky,
            material: mat.clone(),
            brush: self.index,
        })
    }
}

fn nearest_hit(solids: &[SolidBrush], from: Vec3, along: Vec3, mut limit: f32) -> Option<Hit> {
    let mut best = None;
    for solid in solids {
        if let Some(hit) = solid.entry(from, along, limit) {
            limit = hit.t;
            best = Some(hit);
        }
    }
    best
}

fn hemisphere_dir(normal: Vec3, index: usize, count: usize) -> Vec3 {
    let (a, b) = normal.any_orthonormal_pair();
    let z = (index as f32 + 0.5) / count as f32;
    let r = (1. - z * z).max(0.).sqrt();
    let phi = index as f32 * std::f32::consts::TAU * 0.618_034;
    let (sin, cos) = phi.sin_cos();
    (a * (r * cos) + b * (r * sin) + normal * z).normalize_or(normal)
}

/// Where an entity is, unless it is gone.
pub type Alive<'a> = &'a dyn Fn(usize) -> Option<Vec3>;

/// Probes sky leaks, direct lights, and upwind shadow casters at the crosshair hit.
pub fn probe(world: &World, alive: Alive, eye: Vec3, forward: Vec3) -> Option<LightProbe> {
    let solids = SolidBrush::from_world(world);
    let hit = nearest_hit(&solids, eye, forward.normalize_or(Vec3::X), FAR)?;
    let point = eye + forward.normalize_or(Vec3::X) * hit.t;
    let start = point + hit.normal * 0.5;
    let mut rays = Vec::new();
    let mut lines = vec![format!(
        "debug_light: hit ({:.1}, {:.1}, {:.1}) n=({:.2}, {:.2}, {:.2}) brush #{} ({})",
        point.x,
        point.y,
        point.z,
        hit.normal.x,
        hit.normal.y,
        hit.normal.z,
        hit.brush,
        hit.material
    )];

    let sky_hits = trace_sky(&solids, start, hit.normal, &mut rays, &mut lines);
    trace_lights(world, &solids, start, hit.normal, &mut rays, &mut lines);
    trace_shadow_casters(
        world, alive, &solids, point, hit.normal, &mut rays, &mut lines,
    );
    trace_reflection(
        world,
        &solids,
        (point, hit.normal),
        &hit.material,
        &mut rays,
        &mut lines,
    );

    Some(LightProbe {
        hit: point,
        normal: hit.normal,
        material: hit.material,
        brush: hit.brush,
        sky_hits,
        sky_samples: SKY_SAMPLES,
        rays,
        lines,
    })
}

fn trace_sky(
    solids: &[SolidBrush],
    start: Vec3,
    normal: Vec3,
    rays: &mut Vec<ProbeRay>,
    lines: &mut Vec<String>,
) -> usize {
    let mut sky_hits = 0;
    let mut first_leak = None;
    for i in 0..SKY_SAMPLES {
        let dir = hemisphere_dir(normal, i, SKY_SAMPLES);
        if let Some(h) = nearest_hit(solids, start, dir, FAR)
            && h.is_sky
        {
            sky_hits += 1;
            let end = start + dir * h.t.min(512.);
            if first_leak.is_none() {
                first_leak = Some(start + dir * h.t);
            }
            if rays.len() < MAX_SKY_RAYS {
                rays.push(ProbeRay {
                    from: start,
                    to: end,
                    kind: RayKind::SkyLeak,
                    label: (sky_hits == 1).then(|| "sky leak".into()),
                });
            }
        }
    }
    match first_leak {
        Some(at) => lines.push(format!(
            "  sky: {sky_hits}/{SKY_SAMPLES} rays hit sky (first at {:.0}, {:.0}, {:.0})",
            at.x, at.y, at.z
        )),
        None => lines.push(format!("  sky: 0/{SKY_SAMPLES} (sealed)")),
    }
    sky_hits
}

fn trace_lights(
    world: &World,
    solids: &[SolidBrush],
    start: Vec3,
    normal: Vec3,
    rays: &mut Vec<ProbeRay>,
    lines: &mut Vec<String>,
) {
    let mut hits: Vec<(f32, String, Vec3)> = Vec::new();
    let mut blocked = 0usize;
    let recorded = world.lighting.as_deref().map_or(&[][..], |l| &l.lights);
    for (idx, light) in recorded.iter().enumerate() {
        check_world_light(
            idx,
            light,
            solids,
            (start, normal),
            (&mut hits, &mut blocked),
        );
    }
    for (idx, entity) in world.entities.iter().enumerate() {
        check_entity_light(
            idx,
            entity,
            recorded,
            solids,
            (start, normal),
            (&mut hits, &mut blocked),
        );
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines.push(format!(
        "  lights: {} direct hit(s), {blocked} blocked nearby",
        hits.len()
    ));
    for (dist, label, origin) in hits.into_iter().take(MAX_LIGHT_RAYS) {
        lines.push(format!(
            "    hit {label} at ({:.0}, {:.0}, {:.0}) d={dist:.0}",
            origin.x, origin.y, origin.z
        ));
        rays.push(ProbeRay {
            from: start,
            to: origin,
            kind: RayKind::LightHit,
            label: Some(label),
        });
    }
}

fn check_world_light(
    idx: usize,
    light: &WorldLight,
    solids: &[SolidBrush],
    (start, normal): (Vec3, Vec3),
    (hits, blocked): (&mut Vec<(f32, String, Vec3)>, &mut usize),
) {
    if matches!(
        light.kind,
        EmitType::Sky | EmitType::SkyAmbient | EmitType::Quake
    ) {
        return;
    }
    let delta = light.origin - start;
    let dist = delta.length();
    if dist < 1. || (light.radius > 0. && dist > light.radius) || dist > 1500. {
        return;
    }
    let dir = delta / dist;
    if dir.dot(normal) <= 0.01 {
        return;
    }
    if nearest_hit(solids, start, dir, (dist - 1.).max(0.5)).is_some() {
        *blocked += 1;
        return;
    }
    hits.push((dist, format!("bsp#{idx} s{}", light.style), light.origin));
}

fn check_entity_light(
    idx: usize,
    entity: &Entity,
    recorded: &[WorldLight],
    solids: &[SolidBrush],
    (start, normal): (Vec3, Vec3),
    (hits, blocked): (&mut Vec<(f32, String, Vec3)>, &mut usize),
) {
    if !matches!(entity.class(), "light" | "light_spot") {
        return;
    }
    let origin = entity.origin();
    if recorded
        .iter()
        .any(|l| l.origin.distance_squared(origin) < 1.)
    {
        return;
    }
    let delta = origin - start;
    let dist = delta.length();
    let max_dist = entity
        .get("_zero_percent_distance")
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|&d| d > 0.)
        .unwrap_or(600.);
    if dist < 1. || dist > max_dist {
        return;
    }
    let dir = delta / dist;
    if dir.dot(normal) <= 0.01 {
        return;
    }
    if nearest_hit(solids, start, dir, (dist - 1.).max(0.5)).is_some() {
        *blocked += 1;
        return;
    }
    let name = entity
        .get("targetname")
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("ent#{idx}"));
    let style = entity.get("style").unwrap_or("0");
    hits.push((dist, format!("{name} s{style}"), origin));
}

fn trace_shadow_casters(
    world: &World,
    alive: Alive,
    solids: &[SolidBrush],
    point: Vec3,
    normal: Vec3,
    rays: &mut Vec<ProbeRay>,
    lines: &mut Vec<String>,
) {
    let control = ShadowControl::from_world(world);
    let sunlit = control.sun.map(|_| control.cast(true));
    let steep = ("shadows", Some(control.cast(false)));
    for (what, cast) in [steep, ("shadows of what the sun reaches", sunlit)] {
        let Some((way, distance)) = cast else {
            continue;
        };
        if normal.dot(way) > -0.01 {
            lines.push(format!("  {what}: surface faces away from shadow_control"));
            continue;
        }
        let casters = upwind(world, alive, solids, (point, normal), (way, distance));
        lines.push(format!("  {what}: {} upwind caster(s)", casters.len()));
        for (along, label, origin, blocked) in casters.into_iter().take(MAX_SHADOW_RAYS) {
            let state = if blocked { "blocked" } else { "clear" };
            lines.push(format!(
                "    caster {label} at ({:.0}, {:.0}, {:.0}) d={along:.0} [{state}]",
                origin.x, origin.y, origin.z
            ));
            rays.push(ProbeRay {
                from: point,
                to: origin,
                kind: RayKind::ShadowCaster,
                label: Some(format!("{label} [{state}]")),
            });
        }
    }
}

/// What may throw a shadow along `way` on a point, the nearest first: how far it is, its name, its
/// origin and whether a wall is between.
fn upwind(
    world: &World,
    alive: Alive,
    solids: &[SolidBrush],
    (point, normal): (Vec3, Vec3),
    (way, max_dist): (Vec3, f32),
) -> Vec<(f32, String, Vec3, bool)> {
    let back = -way;
    let mut casters = Vec::new();
    for (idx, entity) in world.entities.iter().enumerate() {
        let class = entity.class();
        if !class.starts_with("prop_") && !class.starts_with("npc_") {
            continue;
        }
        let Some(origin) = alive(idx) else {
            continue;
        };
        let rel = origin - point;
        let along = rel.dot(back);
        if along <= 1. || along > max_dist + 48. {
            continue;
        }
        let lateral = (rel - back * along).length();
        if lateral > 48. {
            continue;
        }
        let blocked = nearest_hit(solids, point + normal * 0.5, back, along - 1.).is_some();
        let name = entity
            .get("targetname")
            .filter(|s| !s.is_empty())
            .unwrap_or(class);
        casters.push((along, format!("{name} ({class})"), origin, blocked));
    }
    casters.sort_by(|a, b| a.0.total_cmp(&b.0));
    casters
}

fn trace_reflection(
    world: &World,
    solids: &[SolidBrush],
    (point, normal): (Vec3, Vec3),
    material: &str,
    rays: &mut Vec<ProbeRay>,
    lines: &mut Vec<String>,
) {
    let gloss = modkit_core::look::of(material)
        .and_then(|l| l.gloss)
        .map(|g| format!(" gloss={g:.2}"))
        .unwrap_or_default();
    let nearest = world
        .cubemap_origins
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            a.distance_squared(point)
                .total_cmp(&b.distance_squared(point))
        });
    let Some((idx, &origin)) = nearest else {
        lines.push(format!("  reflect: no env_cubemap in map{gloss}"));
        return;
    };
    let delta = origin - point;
    let dist = delta.length();
    let occluded =
        dist > 1. && nearest_hit(solids, point + normal * 0.5, delta / dist, dist - 1.).is_some();
    let state = if occluded { "through wall" } else { "clear" };
    lines.push(format!(
        "  reflect: cubemap#{idx} at ({:.0}, {:.0}, {:.0}) d={dist:.0} [{state}]{gloss}",
        origin.x, origin.y, origin.z
    ));
    rays.push(ProbeRay {
        from: point,
        to: origin,
        kind: RayKind::Cubemap,
        label: Some(format!("cubemap#{idx} [{state}]")),
    });
}

/// Projects the pinned probe's 3D rays, source/caster/cubemap box markers, and labels into screen space.
pub fn project(probe: &LightProbe, camera: &Camera) -> (Vec<ProbeLine>, Vec<ProbeLabel>) {
    let mut lines = Vec::new();
    let mut labels = Vec::new();
    for ray in &probe.rays {
        if let Some(ends) = segment(camera, ray.from, ray.to) {
            lines.push(ProbeLine {
                ends,
                kind: ray.kind,
            });
            if let Some(text) = &ray.label {
                let at = camera.project(ray.to).unwrap_or(ends[1]);
                labels.push(ProbeLabel {
                    at,
                    text: text.clone(),
                    kind: ray.kind,
                });
            }
        }
        let marker = match ray.kind {
            RayKind::LightHit => Some(8.),
            RayKind::ShadowCaster => Some(12.),
            RayKind::Cubemap => Some(10.),
            RayKind::SkyLeak => None,
        };
        if let Some(half) = marker {
            push_box(camera, ray.to, half, ray.kind, &mut lines);
        }
    }
    (lines, labels)
}

fn push_box(camera: &Camera, center: Vec3, half: f32, kind: RayKind, out: &mut Vec<ProbeLine>) {
    let c = |sx: f32, sy: f32, sz: f32| center + Vec3::new(sx * half, sy * half, sz * half);
    let corners = [
        c(-1., -1., -1.),
        c(1., -1., -1.),
        c(1., 1., -1.),
        c(-1., 1., -1.),
        c(-1., -1., 1.),
        c(1., -1., 1.),
        c(1., 1., 1.),
        c(-1., 1., 1.),
    ];
    const EDGES: [(usize, usize); 12] = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    for (a, b) in EDGES {
        if let Some(ends) = segment(camera, corners[a], corners[b]) {
            out.push(ProbeLine { ends, kind });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use modkit_core::Plane;

    fn box_brush(min: Vec3, max: Vec3, material: &str) -> (Brush, Vec<String>) {
        let planes = vec![
            Plane {
                normal: -Vec3::X,
                distance: -min.x,
            },
            Plane {
                normal: Vec3::X,
                distance: max.x,
            },
            Plane {
                normal: -Vec3::Y,
                distance: -min.y,
            },
            Plane {
                normal: Vec3::Y,
                distance: max.y,
            },
            Plane {
                normal: -Vec3::Z,
                distance: -min.z,
            },
            Plane {
                normal: Vec3::Z,
                distance: max.z,
            },
        ];
        (
            Brush {
                contents: 1,
                planes,
            },
            vec![material.to_owned(); 6],
        )
    }

    #[test]
    fn detects_sky_leak_direct_light_and_upwind_shadow_caster() {
        let mut world = World::default();
        // Floor at z = 0..16, sky box overhead at z = 128..144.
        let (floor, floor_m) = box_brush(
            Vec3::new(-128., -128., -16.),
            Vec3::new(128., 128., 0.),
            "tile/floor",
        );
        let (sky, sky_m) = box_brush(
            Vec3::new(-256., -256., 128.),
            Vec3::new(256., 256., 144.),
            "tools/toolsskybox",
        );
        world.brushes.push(floor);
        world.brush_side_materials.push(floor_m);
        world.brushes.push(sky);
        world.brush_side_materials.push(sky_m);
        world.entities.push(Entity {
            properties: vec![
                ("classname".into(), "light".into()),
                ("targetname".into(), "room_lamp".into()),
                ("origin".into(), "0 0 64".into()),
                ("style".into(), "64".into()),
            ],
        });
        world.entities.push(Entity {
            properties: vec![
                ("classname".into(), "shadow_control".into()),
                ("angles".into(), "90 0 0".into()),
                ("distance".into(), "100".into()),
            ],
        });
        world.entities.push(Entity {
            properties: vec![
                ("classname".into(), "prop_dynamic".into()),
                ("targetname".into(), "overhead_box".into()),
                ("origin".into(), "0 0 40".into()),
            ],
        });
        world.cubemap_origins.push(Vec3::new(32., 0., 48.));
        let result = probe(
            &world,
            &|id| Some(world.entities[id].origin()),
            Vec3::new(0., -64., 32.),
            Vec3::new(0., 64., -32.),
        )
        .unwrap();
        assert!(result.sky_hits > 0, "expected sky leak rays");
        assert!(
            result.rays.iter().any(|r| r.kind == RayKind::LightHit),
            "expected direct light ray"
        );
        assert!(
            result.rays.iter().any(|r| r.kind == RayKind::ShadowCaster),
            "expected upwind shadow caster ray"
        );
        assert!(
            result.rays.iter().any(|r| r.kind == RayKind::Cubemap),
            "expected nearest env_cubemap ray"
        );
    }
}
