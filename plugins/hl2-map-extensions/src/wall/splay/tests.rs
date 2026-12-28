use super::{NARROWEST, Splay, Swing, Within};
use crate::angled::carve::minus;
use crate::format::Panel;
use crate::geometry::{Aabb, Facing, Rect};
use crate::wall::sides::{Hole, Line, Wall};
use glam::{Vec2, Vec3};
use modkit_core::{Brush, Surface};

/// Far from the map's origin, where a leaning plane shows rounding.
const AT: Vec2 = Vec2::new(-2005., 700.);
const INNER: f32 = 90.;
const THICK: f32 = 18.;

/// What stands in an opening.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stands {
    Nothing,
    /// A fixed window, which bends with the front of the wall.
    Window,
    /// A door, flat halfway through.
    Door,
}
const ALL: [Stands; 3] = [Stands::Nothing, Stands::Window, Stands::Door];

fn facings() -> impl Iterator<Item = Facing> {
    (0..2).flat_map(|axis| [1., -1.].map(|sign| Facing { axis, sign }))
}

/// An arc in facets of `step` degrees around `centre`, on the side `way` across the wall.
fn arc(centre: Vec2, radius: f32, way: f32, step: u16) -> Line {
    let corner = |n: u16| {
        let angle = (f32::from(n * step) - 72.).to_radians();
        centre + Vec2::new(angle.sin(), angle.cos() * way) * radius
    };
    Line::through(0, (0..=144 / step).map(corner).collect()).unwrap()
}

/// A round wall whose middle is to the side `way`, and the lines of its two faces.
fn round(facing: Facing, way: f32, step: u16) -> Wall {
    let [near, far] = [INNER, INNER + THICK].map(|r| arc(AT, r, way, step));
    let (front, back) = match way == facing.sign {
        true => (far, near),
        false => (near, far),
    };
    Wall {
        facing,
        front,
        back,
    }
}

fn hole(wall: &Wall, stands: Stands, (from, to): (f32, f32), swing: Option<Swing>) -> Hole {
    let rect = Rect {
        min: Vec2::new(AT.x + from, 40.),
        max: Vec2::new(AT.x + to, 120.),
    };
    let middle = match stands {
        Stands::Nothing => None,
        Stands::Window => {
            let depth = -2. * wall.facing.sign;
            Some(wall.front.clone().moved(depth))
        }
        Stands::Door => {
            let (lo, hi) = wall.reach(rect);
            Some(Line::flat((lo + hi) / 2.))
        }
    };
    let half = if stands == Stands::Door { 1. } else { 0. };
    let splay = Splay::of(wall, rect, middle.as_ref(), (swing, half));
    Hole {
        rect,
        rise: None,
        splay,
    }
}

fn panel() -> Panel {
    let text = r#"{ "id": "w", "material": "m", "thickness": 8, "repeat": 64 }"#;
    serde_json::from_str(text).unwrap()
}

/// The two upright sides that are built, each from the front to the back as (along, across):
/// the lower one first.
fn jambs(wall: &Wall, hole: Hole) -> [[Vec2; 2]; 2] {
    let panel = panel();
    let (a, _) = wall.facing.tangents();
    let sides = wall.sides(hole, |_| &panel);
    let upright = sides.iter().filter(|s| s.vertices[0].normal.z.abs() < 0.01);
    let mut found: Vec<[Vec2; 2]> = upright
        .map(|s| {
            let of = |line: &Line| {
                let places = s.vertices.iter().map(|v| {
                    let p = v.position;
                    Vec2::new(p[a], p[wall.facing.axis])
                });
                let off = |p: &Vec2| (line.at(Vec2::splat(p.x)) - p.y).abs();
                let near = places.min_by(|p, q| off(p).total_cmp(&off(q))).unwrap();
                assert!(off(&near) < 0.02, "a side ends off the wall");
                near
            };
            [of(&wall.front), of(&wall.back)]
        })
        .collect();
    found.sort_by(|p, q| p[0].x.total_cmp(&q[0].x));
    found.try_into().unwrap()
}

/// The angles, in degrees, of both sides to the way straight through between them: over 0 for
/// one that leans outward on its way to the front. The wall's faces are as they are there.
fn leans(wall: &Wall, hole: Hole) -> [f32; 2] {
    let [low, high] = jambs(wall, hole);
    let along = ((high[0] - low[0]).normalize() + (high[1] - low[1]).normalize()).normalize();
    [(low, -1.), (high, 1.)].map(|(side, out)| {
        let way = (side[0] - side[1]).normalize();
        (way.dot(along) * out).asin().to_degrees()
    })
}

/// `)<)`: wherever it is in a round wall, whatever stands in it and whichever way that bends.
#[test]
fn both_sides_splay_evenly_where_both_faces_curve() {
    let places = [(-29., 29.), (-24., 24.), (2., 50.), (-66., -18.)];
    for facing in facings() {
        for way in [1., -1.] {
            for step in [3, 9] {
                let wall = round(facing, way, step);
                for (place, stands) in places.iter().flat_map(|p| ALL.map(|s| (*p, s))) {
                    let hole = hole(&wall, stands, place, None);
                    let what = format!("{facing:?} {way} {step} {place:?} {stands:?}");
                    let [low, high] = leans(&wall, hole);
                    assert!((low - high).abs() < 5., "{what}: {low} {high}");
                    // As the wall widens: out to the front if its middle is behind it.
                    let out = way * facing.sign;
                    assert!(low * out > 5. && high * out > 5., "{what}: {low} {high}");
                    // The faces it goes through are square to the way to the wall's middle.
                    let radial = place.1 - place.0;
                    let half = (radial / 2. / (INNER + THICK / 2.)).asin().to_degrees();
                    let most = half * 1.5 + 2.;
                    assert!(
                        low.abs() < most && high.abs() < most,
                        "{what}: {low} {half}"
                    );
                }
            }
        }
    }
}

/// In the middle of a round wall both are the same to the hair, and in line with its middle.
#[test]
fn a_window_in_the_middle_of_a_round_wall_is_a_mirror_image() {
    for facing in facings() {
        for stands in ALL {
            let wall = round(facing, facing.sign, 3);
            let [low, high] = jambs(&wall, hole(&wall, stands, (-29., 29.), None));
            for (l, h) in low.iter().zip(&high) {
                assert!((l.x + h.x - 2. * AT.x).abs() < 0.02, "{l} {h}");
                assert!((l.y - h.y).abs() < 0.02, "{l} {h}");
            }
            let [low, _] = leans(&wall, hole(&wall, stands, (-29., 29.), None));
            let radial = (29. / (INNER + THICK)).asin().to_degrees();
            assert!((low - radial).abs() < 3., "{stands:?}: {low} {radial}");
        }
    }
}

/// `)=|`: square to the flat face, which may go straight or aslant, in front or behind.
#[test]
fn both_sides_are_square_to_a_flat_face() {
    for facing in facings() {
        for way in [1., -1.] {
            for slant in [0f32, 0.2, -0.35] {
                for (place, stands) in [(-24., 24.), (4., 40.)]
                    .into_iter()
                    .flat_map(|p| ALL.map(|s| (p, s)))
                {
                    let bent = round(facing, way, 9);
                    let far = AT.y + way * 40.;
                    let flat = [-90f32, 90.].map(|x| AT + Vec2::new(x, way * 40. + slant * x));
                    let flat = Line::through(0, flat.to_vec()).unwrap();
                    assert_eq!(flat.is_flat(), slant == 0., "{far}");
                    // The flat face is nearer to the middle than the round one.
                    let round = bent.front.furthest((AT.x - 1., AT.x + 1.), way);
                    assert!((round - far) * way > 0.);
                    let (front, back) = match way == facing.sign {
                        true => (bent.front, flat),
                        false => (flat, bent.back),
                    };
                    let wall = Wall {
                        facing,
                        front,
                        back,
                    };
                    let square = Vec2::new(-slant, 1.).normalize();
                    for side in jambs(&wall, hole(&wall, stands, place, None)) {
                        let lean = (side[0] - side[1]).normalize().perp_dot(square);
                        assert!(lean.abs() < 0.01, "{slant} {stands:?} {place:?}: {lean}");
                    }
                }
            }
        }
    }
}

/// A wall that bends elsewhere, or a straight one, is opened as before.
#[test]
fn a_hole_in_a_flat_part_goes_straight_through() {
    let facing = Facing { axis: 0, sign: 1. };
    let bent = |by: f32| {
        let points = [[-90., 0.], [30., 0.], [60., 20.]].map(|[x, y]| AT + Vec2::new(x, y + by));
        Line::through(0, points.to_vec()).unwrap()
    };
    let wall = Wall {
        facing,
        front: bent(16.),
        back: bent(0.),
    };
    assert!(!wall.is_flat());
    for stands in ALL {
        assert_eq!(hole(&wall, stands, (-40., 20.), None).splay, None);
        let flat = Wall::flat(facing, AT.y + 16., AT.y);
        assert_eq!(hole(&flat, stands, (-40., 20.), None).splay, None);
        let round = Wall {
            front: round(facing, 1., 9).front,
            ..flat
        };
        assert_eq!(hole(&round, stands, (-40., 20.), None).splay, None);
    }
}

#[test]
fn a_deep_wall_does_not_close_its_openings() {
    let facing = Facing { axis: 1, sign: 1. };
    let wall = Wall {
        facing,
        front: arc(AT, 110., 1., 3),
        back: arc(AT, 40., 1., 3),
    };
    let hole = hole(&wall, Stands::Window, (-24., 24.), None);
    let [low, high] = jambs(&wall, hole);
    let narrow = low[1].distance(high[1]);
    assert!(narrow > 48. * NARROWEST - 0.5, "{narrow}");
    let [low, high] = leans(&wall, hole);
    assert!((low - high).abs() < 0.1 && low > 2., "{low} {high}");
}

/// A door never turns into a side of its opening: they widen to where it opens, both alike.
/// Where it opens both ways they are square to the wall.
#[test]
fn a_door_turns_clear_of_both_sides() {
    for facing in facings() {
        for way in [1., -1.] {
            let wall = round(facing, way, 3);
            for place in [(-24., 24.), (2., 50.), (-50., -2.)] {
                for (swing, sign) in [(Swing::Higher, 1.), (Swing::Lower, -1.)] {
                    let hole = hole(&wall, Stands::Door, place, Some(swing));
                    if let Some(splay) = hole.splay {
                        assert!(splay.ways[0].x * sign < 1e-4, "{splay:?}");
                        assert!(splay.ways[1].x * sign > -1e-4, "{splay:?}");
                    }
                    let [low, high] = leans(&wall, hole);
                    assert!((low - high).abs() < 5., "{swing:?} {place:?}: {low} {high}");
                }
                let hole = hole(&wall, Stands::Door, place, Some(Swing::Both));
                let [low, high] = leans(&wall, hole);
                assert!(low.abs() < 4. && high.abs() < 4., "{place:?}: {low} {high}");
            }
        }
    }
}

/// A side that would end past the wall is told of, and by how much.
#[test]
fn a_side_that_ends_past_its_wall_is_refused() {
    let facing = Facing { axis: 0, sign: 1. };
    let wall = round(facing, 1., 9);
    // The inner face ends 85.6 from the middle of the wall, the outer one 102.7.
    let place = |from: f32| {
        let hole = hole(&wall, Stands::Nothing, (from, from + 40.), None);
        hole.splay.unwrap().past(&wall, hole.rect)
    };
    assert_eq!(place(0.), None);
    let past = place(60.).unwrap();
    assert!((1. ..20.).contains(&past), "{past}");
}

fn holds(brush: &Brush, p: Vec3, by: f32) -> bool {
    let mut planes = brush.planes.iter();
    planes.all(|q| q.normal.dot(p) <= q.distance + by)
}

/// What is solid ends just where the faces are, under an arch too: every face is flat, in a
/// plane of the hole, and a block with the hole cut out of it is whole around it.
#[test]
fn the_faces_the_hole_and_what_is_cut_agree() {
    let panel = panel();
    for facing in facings() {
        for (place, rise) in [
            ((-29., 29.), Some(12.)),
            ((2., 50.), Some(12.)),
            ((2., 50.), None),
        ] {
            let wall = round(facing, facing.sign, 9);
            let hole = Hole {
                rise,
                ..hole(&wall, Stands::Window, place, None)
            };
            let volume = wall.volume(hole, wall.reach(hole.rect).0).unwrap();
            let sides: Vec<Surface> = wall.sides(hole, |_| &panel);
            assert_eq!(sides.len(), hole.outline().len());
            let (rect, (lo, hi)) = wall.bounds(hole);
            for side in &sides {
                let on = |q: &modkit_core::Plane| {
                    let off = |v: &modkit_core::Vertex| q.normal.dot(v.position) - q.distance;
                    side.vertices.iter().all(|v| off(v).abs() < 0.01)
                        && q.normal.dot(side.vertices[0].normal) < -0.999
                };
                assert!(
                    volume.planes.iter().any(on),
                    "{:?}",
                    side.vertices[0].normal
                );
                for v in &side.vertices {
                    assert!(holds(&volume, v.position, 0.01));
                    let across = v.position[facing.axis];
                    assert!((lo - 0.01..=hi + 0.01).contains(&across));
                }
            }
            let (a, _) = facing.tangents();
            let place = |x: f32, z: f32, across: f32| {
                let mut p = Vec3::ZERO;
                (p[a], p.z, p[facing.axis]) = (x, z, across);
                p
            };
            let block = Aabb {
                min: place(rect.min.x - 40., 0., lo + 0.2),
                max: place(rect.max.x + 40., 160., hi - 0.2),
            };
            let pieces = minus(block.brush(1), &volume);
            let (mut open, mut solid) = (0, 0);
            for i in 0..60u8 {
                for j in 0..40u8 {
                    for k in [0.1f32, 0.37, 0.63, 0.9] {
                        let t = Vec3::splat(k);
                        let mut p = block.min.lerp(block.max, 0.5);
                        p[facing.axis] =
                            block.min.lerp(block.max, 0.).lerp(block.max, t.x)[facing.axis];
                        p[a] =
                            block.min[a] + (block.max - block.min)[a] * (f32::from(i) + 0.37) / 60.;
                        p.z = 160. * (f32::from(j) + 0.41) / 40.;
                        let edge = volume
                            .planes
                            .iter()
                            .any(|q| (q.normal.dot(p) - q.distance).abs() < 0.05);
                        let inside = holds(&volume, p, 0.);
                        let hits = pieces.iter().filter(|b| holds(b, p, 0.)).count();
                        if edge {
                            continue;
                        }
                        assert_eq!(hits > 0, !inside, "{p} {hits}");
                        open += usize::from(inside);
                        solid += usize::from(!inside);
                    }
                }
            }
            assert!(open > 500 && solid > 500, "{open} {solid}");
        }
    }
}

/// A frame made wider and cut by the sides of its hole reaches them all along.
#[test]
fn a_frame_is_cut_to_the_sides_of_its_hole() {
    let facing = Facing { axis: 0, sign: 1. };
    let wall = round(facing, 1., 9);
    let hole = hole(&wall, Stands::Window, (2., 50.), None);
    let middle = wall.front.clone().moved(-2.);
    let within = Within::of(&wall, hole, Vec3::ZERO).unwrap();
    let panel = panel();
    let size = hole.rect.max - hole.rect.min;
    let more = within.more(1., facing);
    let bars = crate::bars::Bars {
        facing,
        middle: &middle,
        at: (hole.rect.min + hole.rect.max) / 2.,
        depth: (-1., 1.),
        panel: &panel,
        paint: None,
        within: Some(&within),
    };
    let pane = crate::window::outline(size - 3., None);
    let outline = crate::window::outline(size + 2. * more, None);
    let (faces, brushes) = bars.build(&outline, &[&pane], false);
    let volume = wall.volume(hole, wall.reach(hole.rect).0).unwrap();
    for brush in &brushes {
        for p in crate::angled::carve::brush_vertices(brush) {
            assert!(holds(&volume, p, 0.03), "{p}");
        }
    }
    let touched = |q: &modkit_core::Plane| {
        let corners = faces.iter().flat_map(|f| &f.vertices);
        let on = corners.filter(|v| (q.normal.dot(v.position) - q.distance).abs() < 0.03);
        on.count()
    };
    // Its front and its back, up and down.
    assert!(within.planes().iter().all(|q| touched(q) >= 4));
}
