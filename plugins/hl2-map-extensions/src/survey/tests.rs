use super::drawn::on_faces;
use super::walls::{Mapping, plain};
use super::*;
use crate::geometry::Aabb;
use crate::{DESCRIPTORS, MapExtensions};
use hl2_map_edit::brush::{self, Sides};
use modkit_core::world_extension::WorldExtension;
use modkit_core::{Brush, Plane, Surface, Vertex};
use std::path::Path;

/// Content with one picture of a storey, 128 x 128 on a wall: a window 32 wide and 64 high in its
/// middle, 32 above its lower edge.
struct Content;

const STOREY: &str = "building_template/house001a";
const GLASS: Rect = Rect {
    min: Vec2::new(0.375, 0.25),
    max: Vec2::new(0.625, 0.75),
};

impl Looks for Content {
    fn picture(&self, material: &str) -> Picture {
        let window = Drawn {
            rect: GLASS,
            arched: false,
        };
        Picture {
            windows: Vec::from_iter((material == STOREY).then_some(window)),
            unsure: material.contains("murky"),
        }
    }
    fn model(&self, _: &str) -> Option<(Vec3, Vec3)> {
        None
    }
}

/// A rectangle of wall, drawn as the map's compiler winds it, with the texture every 128 units.
fn wall(corner: Vec3, facing: f32, size: Vec2, material: &str) -> Surface {
    let out = Vec2::from_angle(facing.to_radians()).extend(0.);
    let right = Basis::facing(out).right;
    let at = |x: f32, y: f32| Vertex {
        position: corner + right * x + Vec3::Z * y,
        normal: out,
        uv: Vec2::new(x, size.y - y) / 128.,
        color: [255; 4],
        light_uv: Vec2::ZERO,
        skin: None,
    };
    Surface {
        background: false,
        material: material.into(),
        vertices: vec![
            at(0., 0.),
            at(0., size.y),
            at(size.x, size.y),
            at(size.x, 0.),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        lightmap: None,
        flex_source: None,
    }
}

/// The brush of a wall, 16 thick; the surface alone cannot be opened.
fn behind(world: &mut World, corner: Vec3, facing: f32, size: Vec2, material: &str) {
    let basis = Basis::facing(Vec2::from_angle(facing.to_radians()).extend(0.));
    let far = corner + basis.right * size.x + Vec3::Z * size.y - basis.out * 16.;
    let side = |normal: Vec3, on: Vec3| Plane {
        normal,
        distance: normal.dot(on),
    };
    let mut planes = vec![
        side(basis.out, corner),
        side(-basis.out, far),
        side(basis.right, far),
        side(-basis.right, corner),
        side(Vec3::Z, far),
        side(-Vec3::Z, corner),
    ];
    // The compiler adds the box around a brush that is none.
    if facing % 90. != 0. {
        let near = [
            corner,
            far - Vec3::Z * size.y,
            corner + basis.right * size.x,
            corner - basis.out * 16.,
        ];
        for normal in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y] {
            let distance = near.iter().map(|p| normal.dot(*p)).fold(f32::MIN, f32::max);
            planes.push(Plane { normal, distance });
        }
    }
    let materials = vec![material.to_owned(); planes.len()];
    world.brushes.push(Brush {
        planes,
        contents: 1,
    });
    world.brush_side_materials.push(materials);
}

/// A street on the ground, with nothing but these walls.
fn street(walls: impl IntoIterator<Item = Surface>) -> World {
    let mut world = World {
        name: "m".into(),
        ..Default::default()
    };
    let bounds = |min, max| Aabb::from_bounds([min, max]);
    let ground = bounds([-2000., -2000., -16.], [2000., 2000., 0.]);
    brush::add(
        &mut world,
        ground,
        &Sides::all("street/a", Default::default()),
        1,
    );
    let sky = bounds([-2000., -2000., 1000.], [2000., 2000., 1016.]);
    let sides = Sides::all("tools/toolsskybox", Default::default());
    brush::add(&mut world, sky, &sides, 1);
    world.surfaces.extend(walls);
    world
}

fn only(world: &World) -> (Building, Facade) {
    let survey = survey(world, &Content);
    let [building] = survey.buildings.as_slice() else {
        panic!("{:#?}", survey.buildings);
    };
    let [facade] = building.facades.as_slice() else {
        panic!("{building:#?}");
    };
    (building.clone(), facade.clone())
}

fn boxes(facade: &Facade, what: &str) -> Vec<[f32; 4]> {
    let own = facade.openings.iter().filter(|f| f.what == what);
    own.map(|f| [f.x, f.y, f.width, f.height]).collect()
}

/// Loads what a survey writes and says how many brushes it made.
fn pasted(world: &mut World, building: &Building, facade: &Facade) -> usize {
    let text = tell::building(building, facade).join("\n");
    let map = format!(
        r#"{{ "game": "hl2", "map": "{}", "buildings": [{text}] }}"#,
        world.name
    );
    let known = Survey {
        map: world.name.clone(),
        buildings: vec![building.clone()],
        ..Default::default()
    };
    let surveys = store::Surveys::just(known, "hl2");
    let library = crate::Library::parse_on(surveys, DESCRIPTORS, &[&map]);
    let extensions = MapExtensions::of(library.unwrap_or_else(|e| panic!("{e}: {map}")));
    let before = world.brushes.len();
    let name = world.name.clone();
    assert!(extensions.extend("hl2", &name, world, &crate::NO_MODELS) > 0);
    let report = extensions.take_report();
    assert_eq!(report.len(), 1, "a problem was reported: {report:?}");
    world.brushes.len() - before
}

#[test]
fn drawn_windows_and_their_storeys_are_measured_from_the_corner() {
    let front = wall(Vec3::new(0., 0., 0.), 0., Vec2::new(256., 256.), STOREY);
    let (building, facade) = only(&street([front]));
    assert_eq!(facade.facade_id, "east_0_0_0");
    assert_eq!((building.pose, building.outdoors), (None, true));
    assert_eq!(
        (facade.corner, facade.facing, facade.width, facade.height),
        ([0.; 3], 0., 256., 256.)
    );
    let windows = [[48., 32.], [176., 32.], [48., 160.], [176., 160.]];
    let windows = windows.map(|[x, y]| [x, y, 32., 64.]).to_vec();
    assert_eq!(boxes(&facade, "window"), windows);
    assert!(facade.openings.iter().all(|f| f.certain));
    let storeys = facade.storeys.iter().map(|s| (s.z, s.from.as_str()));
    let storeys: Vec<_> = storeys.collect();
    assert_eq!(
        storeys,
        [([0., 120.], "picture"), ([128., 248.], "picture")]
    );
}

#[test]
fn a_covered_window_is_uncertain_and_a_buried_one_is_gone() {
    // The upper edge cuts the second row at half its height; the first is below the street.
    let front = wall(Vec3::new(0., 0., -128.), 0., Vec2::new(128., 320.), STOREY);
    let mut front = front;
    for v in &mut front.vertices {
        v.uv.y = (128. - v.position.z) / 128.;
    }
    let (_, facade) = only(&street([front]));
    assert_eq!((facade.corner, facade.height), ([0.; 3], 192.));
    let found: Vec<_> = { facade.openings.iter() }
        .map(|f| (f.y, f.height, f.certain))
        .collect();
    assert_eq!(found, [(32., 64., true), (160., 32., false)]);
}

#[test]
fn openings_end_where_their_facade_ends() {
    let found = |x, y| {
        Found::new(
            "door",
            Rect {
                min: Vec2::new(x, y),
                max: Vec2::new(x + 40., y + 100.),
            },
            Vec2::ZERO,
            String::new(),
        )
    };
    let size = Vec2::new(200., 200.);
    let within = |x, y| {
        found(x, y)
            .within(size)
            .map(|f| (f.x, f.y, f.width, f.height, f.certain))
    };
    assert_eq!(within(20., 0.), Some((20., 0., 40., 100., true)));
    assert_eq!(
        within(20., -1.),
        Some((20., 0., 40., 99., true)),
        "a sill in the ground"
    );
    assert_eq!(
        within(170., 0.),
        Some((170., 0., 30., 100., false)),
        "a part is beside it"
    );
    assert_eq!(within(190., 0.), None);
}

/// Two faces in all but one place are one wall, told once.
#[test]
fn walls_in_one_place_are_told_once() {
    let near = |x: f32, width| wall(Vec3::new(x, 0., 0.), 0., Vec2::new(width, 256.), STOREY);
    let (_, facade) = only(&street([near(0., 128.), near(0.4, 256.)]));
    assert_eq!(facade.width, 256.);
}

/// A name alone says little about a whole band of wall.
#[test]
fn a_band_named_after_windows_is_uncertain() {
    let front = wall(Vec3::ZERO, 0., Vec2::new(800., 200.), "brick/plain001a");
    let look = "building_template/window001a";
    let patch = |y: f32, width| wall(Vec3::new(0.5, y, 40.), 0., Vec2::new(width, 64.), look);
    let (_, facade) = only(&street([front, patch(20., 64.), patch(120., 600.)]));
    let found: Vec<_> = { facade.openings.iter() }
        .map(|f| (f.width, f.certain))
        .collect();
    assert_eq!(found, [(64., true), (600., false)]);
}

/// An upright triangle of terrain has no area from above, and is no ground anywhere.
#[test]
fn an_upright_cliff_elsewhere_is_no_ground() {
    let mut world = street([wall(Vec3::ZERO, 0., Vec2::new(256., 256.), STOREY)]);
    let cliff = wall(
        Vec3::new(900., 900., 200.),
        0.,
        Vec2::new(64., 64.),
        "nature/rock",
    );
    world.terrain.push(cliff);
    let (_, facade) = only(&world);
    assert_eq!((facade.corner, facade.height), ([0.; 3], 256.));
}

#[test]
fn a_door_by_its_name_is_certain_and_one_by_its_size_is_not() {
    let front = wall(Vec3::ZERO, 90., Vec2::new(400., 200.), "brick/plain001a");
    let door = |x: f32, material| wall(Vec3::new(-x, 0.5, 0.), 90., Vec2::new(48., 104.), material);
    let world = street([
        front,
        door(60., "wood/wooddoor001a"),
        door(200., "metal/sheet"),
    ]);
    let (_, facade) = only(&world);
    let doors: Vec<_> = { facade.openings.iter() }
        .map(|f| (f.x, f.width, f.certain))
        .collect();
    assert_eq!(doors, [(60., 48., true), (200., 48., false)]);
}

#[test]
fn what_is_drawn_but_not_measured_is_named() {
    let front = wall(
        Vec3::ZERO,
        0.,
        Vec2::new(256., 256.),
        "building_template/murky",
    );
    let (_, facade) = only(&street([front]));
    assert!(facade.openings.is_empty());
    assert_eq!(facade.unsure, ["building_template/murky"]);
    let storeys: Vec<_> = { facade.storeys.iter() }.map(|s| s.from.as_str()).collect();
    assert_eq!(storeys, ["ground"], "a storey's height above is no room");
}

/// Along the map's axes and at an angle, a pasted building loads and cuts where the windows are.
#[test]
fn a_pasted_building_opens_the_drawn_windows() {
    for facing in [0., 180., 30.] {
        let corner = Vec3::new(100., 50., 0.);
        let size = Vec2::new(256., 256.);
        let mut world = street([wall(corner, facing, size, STOREY)]);
        behind(&mut world, corner, facing, size, STOREY);
        let (building, facade) = only(&world);
        assert_eq!(building.pose.is_some(), facing == 30.);
        assert!(taken(&world).is_empty());
        let all = survey(&world, &Content);
        assert!(pasted(&mut world, &building, &facade) > 0, "{facing}");
        // The map's own faces stay measured, and the room is known as built.
        let rooms = taken(&world);
        assert!(!rooms.is_empty(), "{facing}");
        let told = all.asked("file", &facade.facade_id, Some(&rooms)).unwrap();
        let built = told
            .iter()
            .filter(|l| l.contains("a map file builds there"));
        assert_eq!(built.count(), 2, "{facing}: {told:#?}");
        let basis = Basis::facing(Vec2::from_angle(facing.to_radians()).extend(0.));
        for [x, y, w, h] in boxes(&facade, "window") {
            let middle = corner + basis.right * (x + w / 2.) + Vec3::Z * (y + h / 2.);
            let open = world
                .opened
                .iter()
                .any(|o| o.contains(middle - basis.out * 4.));
            assert!(open, "{facing}: {x} {y}: {:?}", world.opened);
        }
    }
}

/// A corner's mitre makes the wall's brush no box: the building needs a pose to cut it.
#[test]
fn a_mitred_wall_is_cut_by_a_building_with_a_pose() {
    let (size, look) = (Vec2::new(256., 200.), "brick/plain001a");
    let mut world = street([wall(Vec3::ZERO, 0., size, look)]);
    behind(&mut world, Vec3::ZERO, 0., size, look);
    let normal = Vec3::new(-1., -1., 0.).normalize();
    let mitre = Plane {
        normal,
        distance: 0.,
    };
    world.brushes.last_mut().unwrap().planes.push(mitre);
    let (building, facade) = only(&world);
    assert!(facade.beveled);
    let text = tell::building(&building, &facade).join("\n");
    assert!(text.contains(r#""pose": [0, 0, 0]"#), "{text}");
    assert!(pasted(&mut world, &building, &facade) > 0);
}

/// A window with nothing solid behind it is told, but not opened a second time.
#[test]
fn an_open_window_is_not_cut_again() {
    let (building, facade) = only(&street([wall(
        Vec3::ZERO,
        0.,
        Vec2::new(128., 128.),
        STOREY,
    )]));
    assert!(facade.openings.iter().all(|f| f.open && f.certain));
    assert_eq!(tell::building(&building, &facade).len(), 1);
}

#[test]
fn a_wall_without_openings_gets_a_new_door() {
    let (size, look) = (Vec2::new(256., 200.), "brick/plain001a");
    let mut world = street([wall(Vec3::ZERO, 0., size, look)]);
    behind(&mut world, Vec3::ZERO, 0., size, look);
    let (building, facade) = only(&world);
    let text = tell::building(&building, &facade).join("\n");
    assert!(
        text.contains(r#""opening": "door.plain", "x": 104, "y": 0"#),
        "{text}"
    );
    assert!(pasted(&mut world, &building, &facade) > 0);
}

#[test]
fn a_bent_front_is_one_facade_with_a_profile() {
    // Five walls 48 wide, 15 degrees from one to the next.
    let mut at = Vec3::ZERO;
    let walls = [-30., -15., 0., 15., 30.].map(|facing: f32| {
        let front = wall(at, facing, Vec2::new(48., 200.), "brick/plain001a");
        let out = Vec2::from_angle(facing.to_radians()).extend(0.);
        at += Basis::facing(out).right * 48.;
        front
    });
    let (_, facade) = only(&street(walls));
    assert!(
        (facade.facing.min(360. - facade.facing)) < 0.01,
        "{facade:?}"
    );
    assert_eq!(facade.profile.len(), 6);
    let deepest = facade.profile.iter().map(|p| p[1]).fold(0., f32::max);
    let sine = |degrees: f32| 48. * degrees.to_radians().sin();
    assert!((deepest - sine(15.) - sine(30.)).abs() < 0.05, "{facade:?}");
}

/// Of a window drawn across a bend, 8 units are on one facet and 24 on the next.
#[test]
fn a_window_across_a_bend_is_whole() {
    let mut at = Vec3::ZERO;
    let walls = [-15., 0., 15.]
        .into_iter()
        .enumerate()
        .map(|(i, facing): (usize, f32)| {
            let mut front = wall(at, facing, Vec2::new(48., 128.), STOREY);
            for v in &mut front.vertices {
                v.uv.x += (i as f32 * 48. + 8.) / 128.;
            }
            let out = Vec2::from_angle(facing.to_radians()).extend(0.);
            at += Basis::facing(out).right * 48.;
            front
        });
    let (_, facade) = only(&street(walls));
    let [[_, y, width, height]] = boxes(&facade, "window")[..] else {
        panic!("{facade:#?}");
    };
    let seen = 24. + 8. * 15_f32.to_radians().cos();
    assert!((width - seen).abs() < 0.05, "{width}");
    assert_eq!((y, height), (32., 64.));
}

#[test]
fn a_place_finds_the_wall_it_is_on() {
    let near = wall(Vec3::ZERO, 0., Vec2::new(256., 200.), "brick/plain001a");
    let far = wall(
        Vec3::new(-600., 0., 0.),
        0.,
        Vec2::new(256., 200.),
        "brick/plain001a",
    );
    let survey = survey(&street([near, far]), &Content);
    let told = survey.asked("file", "-600,100,64", None).unwrap();
    assert!(told[1].starts_with("east_-600_0_0 of "), "{told:#?}");
    assert!(told.iter().any(|l| l.contains("NOT counted")), "{told:#?}");
    assert!(survey.asked("file", "nowhere", None).is_err());
}

#[test]
fn the_glass_of_a_texture_is_boxed() {
    // Two panes with a bar of two texels between them, the lower corners of an arch, and a speck.
    let (width, height) = (128, 128);
    let glass: Vec<bool> = (0..width * height)
        .map(|i| (i % width, i / width))
        .map(|(x, y)| {
            let pane = (20..40).contains(&x) || (42..62).contains(&x);
            let corner = y < 26 && !(26..56).contains(&x);
            (pane && (20..80).contains(&y) && !corner) || (x == 100 && y == 100)
        })
        .collect();
    let found = windows([width, height], &glass);
    let rect = Rect {
        min: Vec2::new(20., 20.) / 128.,
        max: Vec2::new(62., 80.) / 128.,
    };
    assert_eq!(found, [Drawn { rect, arched: true }]);
    assert!(windows([width, height], &vec![true; width * height]).is_empty());
}

#[test]
fn a_texture_that_lies_aslant_shows_no_box() {
    let mapping = Mapping {
        at: Vec2::ZERO,
        right: Vec2::new(0.007, 0.003),
        up: Vec2::new(0.003, -0.007),
    };
    let rect = Rect {
        min: Vec2::ZERO,
        max: Vec2::splat(256.),
    };
    let face = walls::Face {
        material: STOREY,
        rect,
        mapping,
    };
    let picture = Content.picture(STOREY);
    assert!(on_faces(&[face], |_| &picture).is_empty());
}

#[test]
fn a_compiled_material_is_known_by_its_own_name() {
    assert_eq!(plain("maps/m/brick/wall001a_-10_20_30"), "brick/wall001a");
    assert_eq!(plain("brick/wall001a"), "brick/wall001a");
}

/// The station's facades that were measured by hand for its map file: what they open there is
/// where the survey finds it, a frame a little around the glass.
#[test]
#[ignore = "needs the owned installation"]
fn owned_station_is_measured_as_by_hand() {
    let vfs = crate::station_tests::installed_files();
    let folder = std::env::temp_dir().join(format!("hl2rs-survey-{}", std::process::id()));
    let station = ("hl2", crate::station_tests::STATION);
    let survey = installed::of(vfs, &folder, station, true).unwrap();
    let again = installed::of(vfs, &folder, station, false).unwrap();
    let made = store::generated(&folder, station.0, station.1).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(again == survey, "it is kept as it was made");
    assert!(survey.notes.is_empty(), "{:?}", survey.notes);
    // The one in the repository is as the generator makes it now.
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("map-templates");
    let kept = store::generated(&own, station.0, station.1).unwrap();
    assert!(kept == made, "run `map_template <map> anew`");
    // What was measured by hand since is not what the generator found.
    let survey = made.unwrap();

    let facades: Vec<&Facade> = { survey.buildings.iter() }
        .flat_map(|b| &b.facades)
        .collect();
    // By hand: x, y, width, height, and how far the edges found may be off.
    let glass = 0.5;
    let frame = 3.6;
    let known = [
        (
            "east_-3072_-928_0",
            "window",
            [63., 330.25, 34., 97.25],
            glass,
        ),
        (
            "east_-3072_-928_0",
            "window",
            [60., 199.5, 40., 103.5],
            frame,
        ),
        (
            "east_-3088_-1312_64",
            "window",
            [303., 138.25, 34., 97.25],
            glass,
        ),
        (
            "east_-3088_-1312_64",
            "window",
            [300., 7.5, 40., 103.5],
            frame,
        ),
        (
            "east_-3088_-1312_64",
            "window",
            [172., 135.5, 40., 103.5],
            frame,
        ),
        (
            "south_-1552_-912_0",
            "window",
            [280.25, 96., 64., 80.],
            frame,
        ),
        (
            "south_-1552_-912_0",
            "window",
            [408.25, 96., 64., 80.],
            frame,
        ),
        ("south_-1456_-984_0", "door", [33.4, 0., 64., 112.], glass),
    ];
    for (id, what, [x, y, w, h], off) in known {
        let facade = facades.iter().find(|f| f.facade_id == id);
        let facade = facade.unwrap_or_else(|| panic!("no {id}"));
        let edges = |[x, y, w, h]: [f32; 4]| [x, y, x + w, y + h];
        let hand = edges([x, y, w, h]);
        let found = boxes(facade, what).into_iter().map(edges);
        let nearest = found.map(|f| (0..4).map(|i| (f[i] - hand[i]).abs()).fold(0., f32::max));
        let nearest = nearest.fold(f32::INFINITY, f32::min);
        assert!(nearest <= off, "{id} {what} {hand:?}: {nearest} off");
    }
}
/// What it writes for other walls of a map, along its axes, bent or with mitred ends, loads and
/// cuts them.
#[test]
#[ignore = "needs the owned installation"]
fn owned_buildings_of_a_street_can_be_pasted() {
    const MAP: &str = "d3_c17_02";
    let vfs = crate::station_tests::installed_files();
    let data = vfs.read(&format!("maps/{MAP}.bsp")).unwrap().unwrap();
    let bsp = source_assets::bsp::Bsp::parse(&data).unwrap();
    let world = bsp.world(MAP).unwrap();
    let survey = survey(&world, &installed::Installed(vfs));
    let all = { survey.buildings.iter() }.flat_map(|b| b.facades.iter().map(move |f| (b, f)));
    let opened = |(b, f): &(&Building, &Facade)| tell::building(b, f).len() > 1;
    let all: Vec<_> = all.filter(opened).collect();
    let beveled = all.iter().filter(|(_, f)| f.beveled).take(3);
    for (building, facade) in all.iter().step_by(all.len() / 6).chain(beveled) {
        assert!(
            pasted(&mut world.clone(), building, facade) > 0,
            "{}",
            facade.facade_id
        );
    }
}
