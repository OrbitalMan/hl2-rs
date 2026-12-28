//! Windows that are only drawn on a wall. A texture has them in its alpha channel, where the game
//! keeps how much a place reflects: the glass stands out there to the texel.

use super::walls::{Face, Mapping, joined, near};
use crate::geometry::Rect;
use glam::Vec2;

/// Bars between the panes of one window, as part of a texture 512 wide.
const BAR: f32 = 24. / 512.;
/// The smallest window, in units.
const LEAST: Vec2 = Vec2::new(12., 16.);
/// The least a window's panes cover of the box around them.
const FILLED: f32 = 0.25;
/// The most of a texture that one window takes: more is a wall that reflects all over.
const MOST: f32 = 0.9;
/// How high a picture of one storey is.
const STOREYS: std::ops::RangeInclusive<f32> = 96. ..=200.;
/// Repeats of a texture on one face that are looked through.
const REPEATS: i32 = 64;

/// A window in a texture, in texture coordinates from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    pub rect: Rect,
    /// Its upper corners have no glass.
    pub arched: bool,
}

/// What a texture shows.
#[derive(Clone, Debug, Default)]
pub struct Picture {
    pub windows: Vec<Drawn>,
    /// Nothing says where, but something is drawn on it that is no plain wall.
    pub unsure: bool,
}

/// A window on a wall.
#[derive(Clone, Copy, Debug)]
pub(super) struct Window {
    pub rect: Rect,
    pub arched: bool,
    /// Something covers a part of it.
    pub cut: bool,
    /// The lower edge of the picture it is in, where that is as high as a storey.
    pub floor: Option<f32>,
}

/// A piece of a window that a face shows, and the whole.
#[derive(Clone, Copy)]
struct Piece {
    rect: Rect,
    whole: Rect,
    arched: bool,
    floor: Option<f32>,
}

/// The windows in a texture of `width` x `height` texels, of which `glass` are glass.
pub fn windows([width, height]: [usize; 2], glass: &[bool]) -> Vec<Drawn> {
    let mut seen = vec![false; glass.len()];
    let mut panes: Vec<(Rect, usize)> = Vec::new();
    for start in 0..glass.len() {
        if seen[start] || !glass[start] {
            continue;
        }
        seen[start] = true;
        let (mut low, mut high, mut count) = ([usize::MAX; 2], [0; 2], 0);
        let mut left = vec![start];
        while let Some(i) = left.pop() {
            let (x, y) = (i % width, i / width);
            low = [low[0].min(x), low[1].min(y)];
            high = [high[0].max(x + 1), high[1].max(y + 1)];
            count += 1;
            let beside = [
                (x > 0).then(|| i - 1),
                (x + 1 < width).then(|| i + 1),
                (y > 0).then(|| i - width),
                (y + 1 < height).then(|| i + width),
            ];
            for i in beside.into_iter().flatten() {
                if glass[i] && !seen[i] {
                    seen[i] = true;
                    left.push(i);
                }
            }
        }
        let [min, max] = [low, high].map(|p| Vec2::new(p[0] as f32, p[1] as f32));
        // A speck is dirt.
        if (max - min).min_element() >= 4. {
            panes.push((Rect { min, max }, count));
        }
    }
    let bar = BAR * width.max(height) as f32;
    let size = Vec2::new(width as f32, height as f32);
    let whole = merged(
        panes,
        |a, b| near(a.0, b.0, bar),
        |a, b| (joined(a.0, b.0), a.1 + b.1),
    );
    let kept = whole.into_iter().filter(|(rect, count)| {
        let own = rect.max - rect.min;
        *count as f32 >= FILLED * own.element_product() && own.cmplt(size * MOST).any()
    });
    kept.map(|(rect, _)| Drawn {
        rect: Rect {
            min: rect.min / size,
            max: rect.max / size,
        },
        arched: arched(rect, |x, y| glass[y * width + x]),
    })
    .collect()
}

fn arched(rect: Rect, glass: impl Fn(usize, usize) -> bool) -> bool {
    let size = rect.max - rect.min;
    let (w, h) = ((size.x * 0.08) as usize, (size.y * 0.05) as usize);
    let empty = |from: usize| {
        let mut places = (0..w).flat_map(|x| (0..h).map(move |y| (x, y)));
        places.all(|(x, y)| !glass(from + x, rect.min.y as usize + y))
    };
    let right = (rect.max.x as usize).saturating_sub(w);
    w > 0 && h > 0 && empty(rect.min.x as usize) && empty(right)
}

/// Joins what belongs together until nothing does.
fn merged<T: Copy>(
    mut all: Vec<T>,
    together: impl Fn(&T, &T) -> bool,
    join: impl Fn(T, T) -> T,
) -> Vec<T> {
    let mut i = 0;
    while i < all.len() {
        let other = (0..all.len()).find(|&j| j != i && together(&all[i], &all[j]));
        match other {
            Some(j) => {
                let (low, high) = (i.min(j), i.max(j));
                let last = all.swap_remove(high);
                all[low] = join(all[low], last);
                i = 0;
            }
            None => i += 1,
        }
    }
    all
}

/// The box on the wall of a box in a texture; `None` if the texture lies aslant on it.
fn on_wall(mapping: &Mapping, rect: Rect) -> Option<Rect> {
    let Mapping { at, right, up } = *mapping;
    let turn = right.perp_dot(up);
    let straight = |v: Vec2| v.abs().min_element() < 0.02 * v.abs().max_element();
    if turn.abs() < 1e-9 || !straight(right) || !straight(up) {
        return None;
    }
    let place = |uv: Vec2| {
        let d = uv - at;
        Vec2::new(d.perp_dot(up), right.perp_dot(d)) / turn
    };
    let (a, b) = (place(rect.min), place(rect.max));
    Some(Rect {
        min: a.min(b),
        max: a.max(b),
    })
}

impl Window {
    /// Whether it is more than a sliver, such as a bent window has on its last facet.
    pub fn is_whole(&self) -> bool {
        (self.rect.max - self.rect.min).cmpge(LEAST).all()
    }
}

/// The windows drawn on some faces of a wall, slivers too.
pub(super) fn on_faces<'a>(faces: &[Face], picture: impl Fn(&str) -> &'a Picture) -> Vec<Window> {
    let mut pieces: Vec<Piece> = Vec::new();
    for face in faces {
        let drawn = &picture(face.material).windows;
        if drawn.is_empty() {
            continue;
        }
        let Mapping { at, right, up } = face.mapping;
        let corners = [face.rect.min, face.rect.max].map(|p| [p.x, p.y]);
        let uv = [0, 1, 2, 3].map(|i| at + right * corners[i & 1][0] + up * corners[i >> 1][1]);
        let low = uv
            .into_iter()
            .fold(Vec2::INFINITY, Vec2::min)
            .floor()
            .as_ivec2();
        let high = uv
            .into_iter()
            .fold(Vec2::NEG_INFINITY, Vec2::max)
            .ceil()
            .as_ivec2();
        if (high - low).max_element() > REPEATS {
            continue;
        }
        let upright = up.y < 0.;
        let tiles = (low.x..high.x).flat_map(|x| (low.y..high.y).map(move |y| (x, y)));
        for (tile, window) in tiles.flat_map(|t| drawn.iter().map(move |w| (t, w))) {
            let moved = Vec2::new(tile.0 as f32, tile.1 as f32);
            let rect = Rect {
                min: window.rect.min + moved,
                max: window.rect.max + moved,
            };
            let Some(whole) = on_wall(&face.mapping, rect) else {
                continue;
            };
            let min = whole.min.max(face.rect.min);
            let max = whole.max.min(face.rect.max);
            if (max - min).min_element() > 0.1 {
                let tile = Rect {
                    min: moved,
                    max: moved + 1.,
                };
                let tile = on_wall(&face.mapping, tile)
                    .filter(|t| upright && STOREYS.contains(&(t.max.y - t.min.y)));
                pieces.push(Piece {
                    rect: Rect { min, max },
                    whole,
                    arched: window.arched && upright,
                    floor: tile.map(|t| t.min.y),
                });
            }
        }
    }
    let pieces = merged(
        pieces,
        |a, b| near(a.rect, b.rect, 0.6),
        |a, b| Piece {
            rect: joined(a.rect, b.rect),
            whole: joined(a.whole, b.whole),
            arched: a.arched || b.arched,
            floor: { a.floor.into_iter().chain(b.floor) }.reduce(f32::min),
        },
    );
    let shown = pieces.into_iter().map(|p| Window {
        rect: p.rect,
        arched: p.arched,
        cut: (p.whole.max - p.whole.min - (p.rect.max - p.rect.min)).max_element() > 1.,
        floor: p.floor,
    });
    shown.collect()
}
