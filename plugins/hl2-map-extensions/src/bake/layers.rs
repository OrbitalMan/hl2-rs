//! Light that can be switched, each style's in a layer of its own beside the plain light: direct
//! light from its lamps plus radiosity bounce between new faces.

use super::doors::{New, Numbers, Open, Solved};
use super::lights::Light;
use super::page::{Normals, Texel};
use super::{Gather, Lit, add, level, shine, uncover};
use crate::circuits::FIRST_STYLE;
use glam::Vec3;
use modkit_core::world_extension::{ModelAmbient, levelled};
use modkit_core::{StyleSamples, StyledLightmap};
use std::collections::BTreeSet;
use std::sync::Arc;

/// A face whose layer is nowhere brighter than this has none.
pub(super) const SHOWS: f32 = 0.004;

/// The light one style gives a face's texels.
#[derive(Clone)]
pub(super) struct Layer {
    pub(super) style: u16,
    pub(super) light: Vec<Texel>,
}

/// What a layer has: the light of a style (0: of all that burns steadily) that comes with these
/// doors open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Key {
    pub(super) of: u16,
    pub(super) open: Open,
}

impl Key {
    /// The least there can be of it: with doors open there may be less than with them closed.
    pub(super) fn least(self) -> Vec3 {
        match self.open {
            Open::NO => Vec3::ZERO,
            _ => Vec3::MIN,
        }
    }
}

/// What a texel gets of each layer that reaches it.
pub(super) type Parts = Vec<(Key, Texel)>;

/// Adds so much of a light to that of its layer.
pub(super) fn add_part(parts: &mut Parts, (key, light): (Key, Texel), by: f32) {
    let known = parts.iter().position(|(own, _)| *own == key);
    let n = known.unwrap_or_else(|| {
        parts.push((key, Texel::default()));
        parts.len() - 1
    });
    let sums = parts[n].1.iter_mut().zip(light);
    sums.for_each(|(sum, light)| *sum += light * by);
}

impl Gather<'_> {
    /// The switched light at a texel's points.
    pub(super) fn switched(&self, points: &[Vec3], normals: &Normals) -> Parts {
        let lights: Vec<&Light> = self.switched.iter().collect();
        self.switched_by(points, normals, &lights)
    }

    /// The same of these lights, in the order of their styles.
    pub(super) fn switched_by(
        &self,
        points: &[Vec3],
        normals: &Normals,
        lights: &[&Light],
    ) -> Parts {
        let mut parts = Parts::new();
        for light in lights {
            let (shut, through) = shine(light, &self.scene, points, normals);
            for (open, arrives) in [(Open::NO, shut)].into_iter().chain(through) {
                if arrives[0] == Vec3::ZERO {
                    continue;
                }
                let key = Key {
                    of: light.style,
                    open,
                };
                add_part(&mut parts, (key, arrives), 1.);
            }
        }
        parts
            .iter_mut()
            .for_each(|(_, light)| *light = level(*light));
        parts
    }

    /// Adds bounced switched light (closed and through open doors) to `parts`.
    pub(super) fn bounced_switched(
        &self,
        lit: &Lit,
        normals: &Normals,
        settled: &[Circuit],
        parts: &mut Parts,
    ) {
        if settled.is_empty() {
            return;
        }
        let weights = self.weights(normals);
        for Circuit { style, light, .. } in settled {
            let solved = &**light;
            let mut sum = Texel::default();
            for link in &lit.looked.open {
                let handed = self.given(&solved.shut, link.texel());
                if handed != Vec3::ZERO {
                    add(&mut sum, handed, &weights, self.looks[link.look()]);
                }
            }
            let shut_key = Key {
                of: *style,
                open: Open::NO,
            };
            let shut = match parts.iter_mut().find(|(k, _)| *k == shut_key) {
                Some((_, existing)) => {
                    if sum[0].max_element() > 0. {
                        existing
                            .iter_mut()
                            .zip(sum)
                            .for_each(|(dst, add)| *dst += add);
                        *existing = level(*existing);
                    }
                    *existing
                }
                None if sum[0].max_element() > 0. => {
                    let leveled = level(sum);
                    parts.push((shut_key, leveled));
                    leveled
                }
                None => Texel::default(),
            };
            if !solved.open.is_empty() {
                parts.retain(|(k, _)| !(k.of == *style && k.open != Open::NO));
                parts.extend(self.through_of(lit, normals, solved, &shut, *style));
            }
        }
    }

    /// The light of each circuit that the new faces hand on. `kept`: what the last bake had, if
    /// nothing but lamps is another since.
    pub(super) fn circuits(&self, new: &New, kept: Option<&[Circuit]>) -> Vec<Circuit> {
        let styles: BTreeSet<u16> = self.switched.iter().map(|l| l.style).collect();
        let mut settled = Vec::new();
        for style in styles {
            let direct = new.direct(style);
            let known = kept.and_then(|kept| kept.iter().find(|c| c.style == style));
            if let Some(known) = known.filter(|known| known.direct == direct) {
                settled.push(known.clone());
                continue;
            }
            let key = Key {
                of: style,
                open: Open::NO,
            };
            let first = new.lit.iter().enumerate().map(|(n, lit)| {
                let own = lit.switched.iter().find(|(k, _)| *k == key);
                own.map_or(Vec3::ZERO, |(_, l)| l[0]) * new.takes(n)
            });
            let first: Vec<Vec3> = first.collect();
            if first.iter().all(|l| l.max_element() <= SHOWS) {
                continue;
            }
            let shut = self.settle_from(first, |n, light| {
                let handed = new.lit[n].looked.open.iter();
                let handed = handed.map(|link| self.given(light, link.texel()));
                handed.sum::<Vec3>() / self.looks.len() as f32 * new.takes(n)
            });
            settled.push(Circuit {
                style,
                direct,
                light: Arc::new(self.solved_of(new, shut, style)),
            });
        }
        settled
    }
}

/// What the new faces hand on of the light of a circuit's lamps.
#[derive(Clone)]
pub(super) struct Circuit {
    pub(super) style: u16,
    /// What they get straight from them, as a sum.
    pub(super) direct: u64,
    pub(super) light: Arc<Solved>,
}

/// The layers of a face of `size` texels: the style parts of each texel, `None` for one inside
/// something solid.
pub(super) fn gathered<'a>(
    texels: impl Iterator<Item = Option<&'a Parts>> + Clone,
    size: (usize, usize),
    numbers: &mut Numbers,
) -> Vec<Layer> {
    let mut layers = Vec::<Layer>::new();
    for (n, parts) in texels.clone().enumerate() {
        for (key, light) in parts.into_iter().flatten() {
            let style = numbers.style(*key);
            let known = layers.iter().position(|l| l.style == style);
            let layer = known.unwrap_or_else(|| {
                let light = vec![Texel::default(); size.0 * size.1];
                layers.push(Layer { style, light });
                layers.len() - 1
            });
            layers[layer].light[n] = *light;
        }
    }
    layers.retain(|layer| {
        let enough = numbers.enough(layer.style).unwrap_or(SHOWS);
        let shows = |t: &Texel| t[0].abs().max_element() > enough;
        layer.light.iter().any(shows)
    });
    layers.sort_by_key(|layer| layer.style);
    if !layers.is_empty() {
        let hidden: Vec<bool> = texels.map(|parts| parts.is_none()).collect();
        for layer in &mut layers {
            uncover(&mut layer.light, size, |n| hidden[n], |n| hidden[n]);
        }
    }
    layers
}

/// Has the layers of a face begin with its plain light, if there are any.
pub(super) fn begin_with(layers: &mut Vec<Layer>, plain: &[Texel]) {
    layers.retain(|layer| layer.style != 0);
    layers.sort_by_key(|layer| layer.style);
    if !layers.is_empty() {
        let light = plain.to_vec();
        layers.insert(0, Layer { style: 0, light });
    }
}

/// The record of a face with `layers`, all it has, whose first texel is at `from` on a page.
pub(super) fn styled(
    layers: &[Layer],
    (page, from): (usize, (usize, usize)),
    (width, height): (usize, usize),
) -> StyledLightmap {
    let samples = |k: usize| -> StyleSamples {
        let of = |l: &Layer| (l.style, l.light.iter().map(|t| t[k].to_array()).collect());
        layers.iter().map(of).collect()
    };
    StyledLightmap {
        page,
        x: from.0,
        y: from.1,
        width,
        height,
        styles: samples(0),
        bump_styles: Some([samples(1), samples(2), samples(3)]),
    }
}

/// The layers a face has already on the part of its page from `from` on, and whether they are
/// partly the map compiler's, whose light no change follows.
pub(super) fn known(
    face: &StyledLightmap,
    from: (usize, usize),
    (width, height): (usize, usize),
) -> (Vec<Layer>, bool) {
    let place = |n: usize| {
        let x = (from.0 + n % width).saturating_sub(face.x);
        let y = (from.1 + n / width).saturating_sub(face.y);
        y.min(face.height - 1) * face.width + x.min(face.width - 1)
    };
    let layer = |(i, (style, plain)): (usize, &(u16, Vec<[f32; 3]>))| {
        let bumps = face.bump_styles.as_ref();
        let texel = |n: usize| -> Texel {
            std::array::from_fn(|k| {
                let bump = k.checked_sub(1).zip(bumps);
                let samples = bump.map_or(plain, |(k, bumps)| &bumps[k][i].1);
                Vec3::from(samples[place(n)])
            })
        };
        Layer {
            style: *style,
            light: (0..width * height).map(texel).collect(),
        }
    };
    let layers = face.styles.iter().enumerate().map(layer).collect();
    let compiled = |(style, _): &(u16, _)| (1..FIRST_STYLE).contains(style);
    (layers, face.styles.iter().any(compiled))
}

/// Whether two sets of layers of a face show the same light.
pub(super) fn alike(a: &[&Layer], b: &[&Layer]) -> bool {
    let close = |(a, b): (&Texel, &Texel)| (a[0] - b[0]).abs().max_element() <= SHOWS;
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.style == b.style && a.light.iter().zip(&b.light).all(close))
}

/// What the sides of a cube have of each layer.
pub(super) type Sides = [Parts; 6];

/// The cube of one layer.
fn cube_of(sides: &Sides, key: Key) -> [Vec3; 6] {
    sides.each_ref().map(|parts| {
        let own = parts.iter().find(|(k, _)| *k == key);
        own.map_or(Vec3::ZERO, |(_, light)| light[0])
    })
}

/// Whether the light of a cube can be seen.
pub(super) fn shows(cube: &[Vec3; 6]) -> bool {
    cube.iter().any(|light| light.abs().max_element() > SHOWS)
}

/// The layers of a cube of light by style, from those of its sides; what shows on none is left
/// out.
pub(super) fn of_cube(sides: &Sides, numbers: &mut Numbers) -> Vec<(u16, [Vec3; 6])> {
    let keys: BTreeSet<Key> = sides.iter().flatten().map(|(key, _)| *key).collect();
    let all = keys.into_iter().map(|key| (key, cube_of(sides, key)));
    all.filter(|(_, cube)| shows(cube))
        .map(|(key, cube)| (numbers.style(key), cube))
        .collect()
}

/// The same for a tall model from those at its heights, each layer with levels of its own.
pub(super) fn of_heights(light: &mut ModelAmbient, heights: &[Sides; 12], numbers: &mut Numbers) {
    let parts = heights.iter().flatten().flatten();
    let keys: BTreeSet<Key> = parts.map(|(key, _)| *key).collect();
    for key in keys {
        let (cube, levels) = levelled(&heights.each_ref().map(|sides| cube_of(sides, key)));
        if shows(&cube) {
            light.styles.push((numbers.style(key), cube));
            light.levels.push(levels);
        }
    }
}
