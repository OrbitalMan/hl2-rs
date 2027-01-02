//! Every model door of the installed station is as bright as the walls around it, by day and at
//! night.

use crate::night_tests::build;
use crate::{DESCRIPTORS, Library, MAPS, MapExtensions, bake, styles::DEFAULT};
use glam::{Quat, Vec3};
use modkit_core::lighting::{Around, LightState, SideLight};
use modkit_core::world_extension::WorldExtension as _;
use modkit_core::{Entity, Surface, World};

/// How many times as bright as the walls around it a side may be, or they as it.
const APART: f32 = 2.;
/// What is darker than this is black beside anything lit.
const BLACK: f32 = 0.004;
/// SF_DOOR_LOCKED.
const LOCKED: u32 = 2048;
/// How much less than the walls of its darker room a door may have while it stands open, when its
/// sides look along them, and more than those of the brighter one.
const OPEN: [f32; 2] = [0.25, 2.];

fn brightness(light: Vec3) -> f32 {
    light.dot(Vec3::new(0.3, 0.59, 0.11))
}

/// The baked light where a ray first meets a lit face across it, unless that is another room's
/// wall, seen through the doorway of the other leaf.
fn met(world: &World, near: &[&Surface], from: Vec3, way: Vec3) -> Option<f32> {
    let hits = near.iter().flat_map(|face| {
        let triangles = face.indices.as_chunks::<3>().0.iter();
        triangles.filter_map(|t| {
            let [a, b, c] = t.map(|i| &face.vertices[i as usize]);
            let (ab, ac) = (b.position - a.position, c.position - a.position);
            let normal = ab.cross(ac);
            let along = normal.dot(way);
            if along.abs() < normal.length() * 0.7 {
                return None;
            }
            let far = normal.dot(a.position - from) / along;
            let at = from + way * far - a.position;
            let u = at.cross(ac).dot(normal) / normal.length_squared();
            let v = ab.cross(at).dot(normal) / normal.length_squared();
            let inside = far > 0. && u >= 0. && v >= 0. && u + v <= 1.;
            let (du, dv) = (b.light_uv - a.light_uv, c.light_uv - a.light_uv);
            inside.then(|| (far, face.lightmap, a.light_uv + du * u + dv * v))
        })
    });
    let first = hits.min_by(|a, b| a.0.total_cmp(&b.0));
    let (_, page, uv) = first.filter(|(far, ..)| *far < AWAY + 48.)?;
    let number = page?;
    let page = &world.lightmaps[number];
    let texel = |share: f32, size: u16| ((share * f32::from(size)) as usize).min(size as usize - 1);
    let (x, y) = (texel(uv.x, page.width), texel(uv.y, page.height));
    // With all its lamps on.
    let layered = world.lightmap_styles.iter().find(|face| {
        let inside = (face.x..face.x + face.width).contains(&x)
            && (face.y..face.y + face.height).contains(&y);
        face.page == number && inside
    });
    if let Some(face) = layered {
        let at = (y - face.y) * face.width + x - face.x;
        let layers = face.styles.iter().map(|(_, light)| Vec3::from(light[at]));
        return Some(brightness(layers.sum()));
    }
    let at = (y * page.width as usize + x) * 4;
    let light = std::array::from_fn(|k| crate::tests::half_to_f32(page.rgba[at + k]));
    Some(brightness(Vec3::from_array(light)))
}

/// How far before a side its walls are looked at from.
const AWAY: f32 = 40.;
/// Where up a door it is compared, in shares of its half height from its middle.
const HEIGHTS: [f32; 3] = [-0.6, 0., 0.6];

/// A side of a door at a height: what it gets, and the middle one of the walls around it.
struct Side {
    gets: f32,
    walls: Option<f32>,
}

/// Both sides of door `id`, turned by `open` degrees from how it stands at first.
fn sides(world: &World, id: usize, open: f32) -> [[Side; 3]; 2] {
    let door = &world.entities[id];
    let own = &world.model_ambient[&id];
    let panel = own.sides.expect("a door has sides");
    let turn = Quat::from_rotation_z(open.to_radians()) * bake::turn(door);
    let data = world.lighting.as_deref().expect("lit");
    let around = Around {
        data,
        volumes: &world.ambient_volumes,
        value: &|_| 1.,
    };
    // One of the map file has a light of its own there, the same at all heights.
    let baked = panel.first.is_some() && open == 0.;
    let mut live = SideLight::new(around, (own, &panel), (door.origin(), turn));
    let (middle, half) = ((panel.min + panel.max) * 0.5, (panel.max - panel.min) * 0.5);
    let thin = match half.x <= half.y {
        true => Vec3::X,
        false => Vec3::Y,
    };
    let (middle, out) = (door.origin() + turn * middle, turn * thin);
    let across = Vec3::Z.cross(out);
    let wide = half.x.max(half.y);
    let close = |s: &&Surface| {
        s.lightmap.is_some()
            && !s.background
            && (s.vertices.iter().map(|v| v.position)).any(|p| p.distance(middle) < 1500.)
    };
    let near: Vec<&Surface> = world.surfaces.iter().filter(close).collect();
    [1., -1.].map(|side| {
        // As someone before this side sees it.
        let (cube, profile) = match baked {
            true => own.lit(|_| 1.),
            false => {
                let (cube, profile) = live.now(around, middle + out * side * AWAY);
                (cube, Some(profile))
            }
        };
        let light = LightState {
            ambient: cube,
            ..Default::default()
        };
        let full = brightness(light.ambient_light(out * side));
        let before = middle + out * side * AWAY;
        let mut heights = HEIGHTS.map(|height| {
            let up = Vec3::Z * half.z * height;
            let level = profile.map_or(1., |p| {
                let at = ((middle.z + up.z - p.base) / p.step).clamp(0., 11.);
                let low = (at as usize).min(10);
                p.levels[low] + (p.levels[low + 1] - p.levels[low]) * (at - low as f32)
            });
            // Those that someone before the door sees too, not of the room next door.
            let wall = |place: Vec3| {
                let seen = data.trace(before, place).is_none();
                seen.then(|| met(world, &near, place, -out * side))?
            };
            let beside = [-wide - 72., -wide - 16., wide + 16., wide + 72.];
            let walls = beside.map(|a| wall(before + across * a + up));
            let mut walls: Vec<f32> = walls.into_iter().flatten().collect();
            if walls.is_empty() && height > 0. {
                // Only the one above it, as in a corridor as wide as the door.
                walls.extend(wall(before + Vec3::Z * (half.z + 16.)));
            }
            walls.sort_by(f32::total_cmp);
            Side {
                gets: full * level,
                walls: walls.get(walls.len() / 2).copied(),
            }
        });
        if baked {
            let walls: Vec<f32> = heights.iter().filter_map(|side| side.walls).collect();
            let mean = walls.iter().sum::<f32>() / walls.len() as f32;
            heights = heights.map(|side| Side {
                walls: side.walls.map(|_| mean),
                ..side
            });
        }
        heights
    })
}

/// `MAP_FILE` names another file to check, and `LIGHT` a folder that keeps its light.
#[test]
#[ignore = "needs the owned installation"]
fn owned_station_doors_are_as_bright_as_the_walls_around_them() {
    let text = std::env::var("MAP_FILE").map(|f| std::fs::read_to_string(f).unwrap());
    let text = text.unwrap_or_else(|_| MAPS[0].to_owned());
    let extensions = MapExtensions::of(Library::parse(DESCRIPTORS, MAPS).unwrap());
    if let Some(folder) = std::env::var_os("LIGHT") {
        extensions.keep_light_in(folder.into());
    }
    let is_door =
        |world: &World, id: usize| world.entities[id].class() == crate::format::MODEL_DOOR;
    let mut wrong = Vec::new();
    for style in [DEFAULT, "night"] {
        let world = build(&extensions, &text, style);
        for id in (0..world.entities.len()).filter(|id| is_door(&world, *id)) {
            let door = &world.entities[id];
            let name = door.get("targetname").unwrap_or("-");
            let closed = sides(&world, id, 0.);
            let mut rooms = Vec::new();
            for (n, heights) in closed.iter().enumerate() {
                let share = |side: &Side| Some((side.gets + BLACK) / (side.walls? + BLACK));
                let shares: Vec<f32> = heights.iter().filter_map(share).collect();
                let lit = heights.each_ref().map(|side| (side.gets, side.walls));
                let told = format!("{style} {id} {name} side {n}: {shares:.2?} {lit:.3?}");
                eprintln!("{told}");
                let apart = |s: &f32| !(1. / APART..=APART).contains(s);
                if shares.is_empty() || shares.iter().any(apart) {
                    wrong.push(told);
                }
                let walls = heights.iter().filter_map(|side| side.walls);
                rooms.push(walls.clone().sum::<f32>() / walls.count() as f32);
            }
            // One that is locked, with no name to unlock it by, never opens: a wall is behind it.
            let flags = door.get("spawnflags").and_then(|f| f.parse::<u32>().ok());
            let opens = name != "-" || flags.unwrap_or(0) & LOCKED == 0;
            // It does not change at once as it leaves the place its light was baked for.
            for (n, ajar) in sides(&world, id, 2.).iter().enumerate() {
                for (ajar, closed) in ajar.iter().zip(&closed[n]) {
                    let share = (ajar.gets + BLACK) / (closed.gets + BLACK);
                    if !(0.8..1.25).contains(&share) {
                        wrong.push(format!("{style} {id} {name} side {n} ajar: {share:.2}"));
                    }
                }
            }
            for open in [90., -90.].into_iter().filter(|_| opens) {
                let all = sides(&world, id, open);
                let gets = all.iter().flatten().map(|side| side.gets).sum::<f32>() / 6.;
                let [dark, bright] = [f32::min, f32::max].map(|f| f(rooms[0], rooms[1]));
                let told = format!("{style} {id} {name} open {open}: {gets:.4} {rooms:.3?}");
                eprintln!("    {told}");
                let most = bright * OPEN[1] + BLACK;
                if gets + BLACK < dark * OPEN[0] + BLACK / 2. || gets > most {
                    wrong.push(told);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Without a file for it a map is as it is installed.
#[test]
fn only_a_map_with_a_file_has_its_doors_lit_by_side() {
    let pairs = |pairs: &[(&str, &str)]| Entity {
        properties: pairs.iter().map(|&(k, v)| (k.into(), v.into())).collect(),
    };
    let door = [("classname", "prop_door_rotating"), ("model", "a/Door.mdl")];
    let told = [&door[..], &[("lightingorigin", "mark")]].concat();
    let prop = [("classname", "prop_dynamic"), ("model", "a/Door.mdl")];
    let large = [&door[..], &[("modelscale", "2")]].concat();
    let shape = modkit_core::ConvexPiece {
        vertices: vec![Vec3::ZERO, Vec3::new(2., 0., 0.), Vec3::new(0., 48., 100.)],
        indices: vec![[0, 1, 2]],
    };
    let models = std::collections::BTreeMap::from([("a/door.mdl".to_owned(), vec![shape])]);
    for (map, lit) in [("m", vec![0, 3]), ("other", vec![])] {
        let file = format!(r#"{{ "game": "hl2", "map": "{map}" }}"#);
        let extensions = MapExtensions::of(Library::parse(DESCRIPTORS, &[&file]).unwrap());
        let mut world = World {
            entities: [&door[..], &told, &prop, &large].map(pairs).into(),
            ..World::default()
        };
        extensions.extend("hl2", "m", &mut world, &models);
        let doors: Vec<usize> = world.model_ambient.keys().copied().collect();
        assert_eq!(doors, lit, "{map}");
        for (id, scale) in [(0, 1.), (3, 2.)].into_iter().filter(|_| map == "m") {
            let sides = world.model_ambient[&id].sides.unwrap();
            let size = Vec3::new(2., 48., 100.) * scale;
            assert_eq!((sides.min, sides.max), (Vec3::ZERO, size));
            assert!(sides.first.is_none(), "no light was baked for it");
        }
    }
}
