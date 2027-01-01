//! New lightmap pages: where each face lies on them and the texels written to them, plain and
//! in the three directions of a bumped material.

use super::cull::Extent;
use super::inputs::Sum;
use super::layers::{self, Layer};
use super::scene::Scene;
use crate::geometry::{Aabb, Facing};
use glam::{USizeVec2, Vec2, Vec3};
use modkit_core::{Lightmap, StyledLightmap, Surface, Vertex, World};
use std::sync::Arc;

/// World units a texel covers, as most of a compiled map.
const LUXEL: f32 = 16.;
/// Page width and greatest height, in texels.
const PAGE: (usize, usize) = (512, 1024);
/// The directions a bumped material is lit from, by its texture's axes and the face's normal
/// (Source SDK `public/bumpvects.h`).
const BUMP: [Vec3; 3] = [
    Vec3::new(0.816_496_6, 0., 0.577_350_26),
    Vec3::new(-0.408_248_3, std::f32::consts::FRAC_1_SQRT_2, 0.577_350_26),
    Vec3::new(-0.408_248_3, -std::f32::consts::FRAC_1_SQRT_2, 0.577_350_26),
];

/// Light of one texel: plain, then by direction.
pub(super) type Texel = [Vec3; 4];
/// The normals to light a face by: its own, then the directions of a bumped material.
pub(super) type Normals = [Vec3; 4];

/// One planar face's place on a page. Its outer texel centres lie on the face's edges.
pub(super) struct Slot {
    pub(super) surface: usize,
    axes: (usize, usize),
    lo: Vec2,
    size: Vec2,
    plane: Vec3,
    normal: Vec3,
    pub(super) normals: Normals,
    /// Texels across and up.
    pub(super) luxels: (usize, usize),
    /// Its first texel among all faces'.
    pub(super) first: usize,
    page: usize,
    corner: (usize, usize),
}

impl Slot {
    /// With a texel for every `luxel` units, or as many as `most` a side.
    pub(super) fn new(
        (surface, face): (usize, &Surface),
        first: usize,
        (luxel, most): (f32, usize),
    ) -> Option<Self> {
        let vertex = face.vertices.first()?;
        let normal = vertex.normal;
        let axes = tangents(normal);
        let flat = |p: Vec3| Vec2::new(p[axes.0], p[axes.1]);
        let corners = face.vertices.iter().map(|v| flat(v.position));
        let (lo, hi) = corners.fold((Vec2::MAX, Vec2::MIN), |(lo, hi), p| (lo.min(p), hi.max(p)));
        let size = (hi - lo).max(Vec2::splat(0.01));
        let along = |size: f32| ((size / luxel).ceil() as usize + 1).min(most);
        Some(Self {
            surface,
            axes,
            lo,
            size,
            plane: vertex.position,
            normal,
            normals: face_normals(face, normal),
            luxels: (along(size.x), along(size.y)),
            first,
            page: 0,
            corner: (0, 0),
        })
    }
    /// Where its texels are, on its `face`.
    pub(super) fn extent(&self, face: &Surface) -> Extent {
        let all = face.vertices.iter().map(|v| v.position);
        let (min, max) = all.fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(p), hi.max(p)));
        Extent::new(Aabb { min, max }, Some((self.plane, self.normal)))
    }
    /// What it is a face of, wherever that is among the others.
    pub(super) fn sum(&self, world: &World, scene: &Scene) -> u64 {
        let surface = &world.surfaces[self.surface];
        Sum::of(|sum| {
            sum.surface(surface);
            sum.place(scene.reflects(&surface.material));
        })
    }
    pub(super) fn texels(&self) -> usize {
        self.luxels.0 * self.luxels.1
    }
    /// A point of texel (`i`, `j`), off its centre by `by` (-0.5 to 0.5 of a texel), a little
    /// in from the face's edges and off its plane.
    pub(super) fn point(&self, (i, j): (usize, usize), by: Vec2) -> Vec3 {
        let steps = Vec2::new(self.luxels.0 as f32 - 1., self.luxels.1 as f32 - 1.);
        let at = (Vec2::new(i as f32, j as f32) + by) / steps * self.size;
        let margin = (self.size / 2.).min(Vec2::splat(0.5));
        let at = self.lo + at.clamp(margin, self.size - margin);
        let mut p = self.plane;
        (p[self.axes.0], p[self.axes.1]) = (at.x, at.y);
        let axis = 3 - self.axes.0 - self.axes.1;
        p[axis] -= self.normal.dot(p - self.plane) / self.normal[axis];
        p + self.normal * 0.5
    }
    /// The texel nearest to a point on the face, among all faces'.
    pub(super) fn texel_at(&self, p: Vec3) -> usize {
        let steps = Vec2::new(self.luxels.0 as f32 - 1., self.luxels.1 as f32 - 1.);
        let t = (Vec2::new(p[self.axes.0], p[self.axes.1]) - self.lo) / self.size;
        let at = (t.clamp(Vec2::ZERO, Vec2::ONE) * steps).round();
        self.first + at.y as usize * self.luxels.0 + at.x as usize
    }
}

/// The axes a face is measured along.
pub(super) fn tangents(normal: Vec3) -> (usize, usize) {
    let axis = normal.abs().max_position();
    Facing { axis, sign: 1. }.tangents()
}

fn face_normals(face: &Surface, normal: Vec3) -> Normals {
    let triangle = face.indices.first_chunk::<3>();
    normals(
        triangle.map(|t| t.map(|i| &face.vertices[i as usize])),
        normal,
    )
}

/// A face's normal and the three directions about it, along the texture's axes on a triangle.
pub(super) fn normals(triangle: Option<[&Vertex; 3]>, normal: Vec3) -> Normals {
    let frame = triangle.and_then(|[a, b, c]| {
        let (p, q) = (b.position - a.position, c.position - a.position);
        let (s, t) = (b.uv - a.uv, c.uv - a.uv);
        let det = s.perp_dot(t);
        let across = (p * t.y - q * s.y) / det;
        let up = (q * s.x - p * t.x) / det;
        let across = across.reject_from(normal).try_normalize()?;
        let up = up.reject_from(normal).reject_from(across).try_normalize()?;
        Some((across, up))
    });
    let (across, up) = frame.unwrap_or_else(|| normal.any_orthonormal_pair());
    let turned = |b: Vec3| across * b.x + up * b.y + normal * b.z;
    [normal, turned(BUMP[0]), turned(BUMP[1]), turned(BUMP[2])]
}

/// Pages filled row by row.
#[derive(Default)]
pub(super) struct Shelf {
    /// How high each page is.
    heights: Vec<usize>,
    at: (usize, usize),
    row: usize,
}

impl Shelf {
    /// Whether a page takes this many texels with their border.
    pub(super) fn takes((w, h): (usize, usize)) -> bool {
        w + 2 <= PAGE.0 && h + 2 <= PAGE.1
    }
    /// A place for this many texels and a border of one around them: the page and its corner.
    pub(super) fn place(&mut self, (w, h): (usize, usize)) -> (usize, (usize, usize)) {
        let (w, h) = (w + 2, h + 2);
        if self.at.0 + w > PAGE.0 {
            (self.at, self.row) = ((0, self.at.1 + self.row), 0);
        }
        if self.heights.is_empty() || self.at.1 + h > PAGE.1 {
            self.heights.push(0);
            (self.at, self.row) = ((0, 0), 0);
        }
        let corner = self.at;
        self.at.0 += w;
        self.row = self.row.max(h);
        let height = self.heights.last_mut().expect("a page");
        *height = (*height).max(corner.1 + h);
        (self.heights.len() - 1, corner)
    }
    /// What comes next starts on a page of its own, so that no place on the pages before
    /// depends on it.
    pub(super) fn turn(&mut self) {
        (self.at, self.row) = ((0, PAGE.1), 0);
    }
    /// Its pages, with nothing on them.
    pub(super) fn blank(&self) -> Vec<Lightmap> {
        let heights = self.heights.iter();
        heights.map(|height| blank((PAGE.0, *height))).collect()
    }
}

fn blank((width, height): (usize, usize)) -> Lightmap {
    let texels = || vec![0u16; width * height * 4];
    Lightmap {
        width: width as u16,
        height: height as u16,
        rgba: texels(),
        bump: Some(Box::new([texels(), texels(), texels()])),
    }
}

/// Gives the slots places one above the other on a page of their own, no wider than the widest.
pub(super) fn stack(slots: &mut [Slot]) -> Lightmap {
    let (mut width, mut height) = (0, 0);
    for slot in slots {
        (slot.page, slot.corner) = (0, (0, height));
        width = width.max(slot.luxels.0 + 2);
        height += slot.luxels.1 + 2;
    }
    blank((width, height))
}

/// Which texel being lit each texel of the map's pages is.
pub(super) struct Sheet {
    /// The first of each page among all.
    firsts: Vec<usize>,
    texels: Vec<u32>,
}

impl Sheet {
    const NONE: u32 = u32::MAX;

    /// `places`: the page and the place there of each texel being lit. Of two in one place the last
    /// counts, as the last is written there.
    pub(super) fn new(
        pages: &[Arc<Lightmap>],
        places: impl Iterator<Item = (usize, USizeVec2)>,
    ) -> Self {
        let (mut firsts, mut count) = (Vec::new(), 0);
        for page in pages {
            firsts.push(count);
            count += usize::from(page.width) * usize::from(page.height);
        }
        let mut texels = vec![Self::NONE; count];
        for (n, (page, at)) in places.enumerate() {
            texels[firsts[page] + at.y * usize::from(pages[page].width) + at.x] = n as u32;
        }
        Self { firsts, texels }
    }

    /// That of a page and a texel's number there.
    pub(super) fn texel(&self, at: Option<(usize, usize)>) -> Option<u32> {
        let (page, n) = at?;
        Some(self.texels[self.firsts[page] + n]).filter(|n| *n != Self::NONE)
    }
}

/// Gives each of `faces` (indices into `surfaces`) a place.
pub(super) fn lay_out(surfaces: &[Surface], faces: &[usize]) -> (Vec<Slot>, Shelf) {
    let mut shelf = Shelf::default();
    let mut slots = Vec::new();
    let mut first = 0;
    for &surface in faces {
        let Some(mut slot) = Slot::new((surface, &surfaces[surface]), first, (LUXEL, PAGE.0 - 2))
        else {
            continue;
        };
        (slot.page, slot.corner) = shelf.place(slot.luxels);
        first += slot.texels();
        slots.push(slot);
    }
    (slots, shelf)
}

/// Writes `light`, `w` by `h` texels, at a corner of a page, with a border that repeats its edge
/// so that filtering never reads a neighbour.
pub(super) fn put(
    page: &mut Lightmap,
    corner: (usize, usize),
    (w, h): (usize, usize),
    light: &[Texel],
) {
    let wide = usize::from(page.width);
    let [a, b, c] = page.bump.as_deref_mut().expect("bumped");
    let mut layers = [&mut page.rgba, a, b, c];
    for j in 0..h + 2 {
        for i in 0..w + 2 {
            let (x, y) = (i.clamp(1, w) - 1, j.clamp(1, h) - 1);
            let at = ((corner.1 + j) * wide + corner.0 + i) * 4;
            for (layer, color) in layers.iter_mut().zip(&light[y * w + x]) {
                for (c, value) in color.to_array().into_iter().chain([1.]).enumerate() {
                    layer[at + c] = half(value);
                }
            }
        }
    }
}

/// The first texel inside the border that `put` writes at a corner.
pub(super) fn inside(corner: (usize, usize)) -> (usize, usize) {
    (corner.0 + 1, corner.1 + 1)
}

/// Writes light over that of some texels, of a page of any size.
pub(super) fn set(
    page: &mut Lightmap,
    from: (usize, usize),
    (w, h): (usize, usize),
    light: &[Texel],
) {
    let wide = usize::from(page.width);
    let bumps = page.bump.as_deref_mut().into_iter().flatten();
    for (k, layer) in std::iter::once(&mut page.rgba).chain(bumps).enumerate() {
        for (n, texel) in light.iter().enumerate().take(w * h) {
            let at = ((from.1 + n / w) * wide + from.0 + n % w) * 4;
            let light = texel[k].to_array().map(half);
            layer[at..at + 3].copy_from_slice(&light);
        }
    }
}

/// Writes the faces' light to `pages`, which go after the map's `base`, and points the faces at
/// them; `layers` has each face's switched light. Returns the records of faces that have any.
pub(super) fn write(
    surfaces: &mut [Surface],
    slots: &[Slot],
    (light, layers): (&[Texel], &[Vec<Layer>]),
    (pages, base): (&mut [Lightmap], usize),
) -> Vec<StyledLightmap> {
    let mut styled = Vec::new();
    for (slot, layers) in slots.iter().zip(layers) {
        let page = &mut pages[slot.page];
        let (w, h) = slot.luxels;
        let light = &light[slot.first..][..w * h];
        put(page, slot.corner, slot.luxels, light);
        if !layers.is_empty() {
            let place = (base + slot.page, inside(slot.corner));
            styled.push(layers::styled(layers, place, slot.luxels));
        }
        let surface = &mut surfaces[slot.surface];
        let steps = Vec2::new(w as f32 - 1., h as f32 - 1.);
        let corner = Vec2::new(slot.corner.0 as f32, slot.corner.1 as f32) + 1.5;
        for v in &mut surface.vertices {
            let flat = Vec2::new(v.position[slot.axes.0], v.position[slot.axes.1]);
            let texel = corner + (flat - slot.lo) / slot.size * steps;
            v.light_uv = texel / size(page);
        }
        surface.lightmap = Some(base + slot.page);
    }
    styled
}

/// A page's texels across and down.
pub(super) fn size(page: &Lightmap) -> Vec2 {
    Vec2::new(f32::from(page.width), f32::from(page.height))
}

/// Baked light at `uv`, filtered as it is drawn.
pub(crate) fn sample(lightmap: &Lightmap, uv: Vec2) -> Vec3 {
    let size = (usize::from(lightmap.width), usize::from(lightmap.height));
    let at = (uv * Vec2::new(size.0 as f32, size.1 as f32) - 0.5).max(Vec2::ZERO);
    let texel = |x: usize, y: usize| {
        let i = (y.min(size.1 - 1) * size.0 + x.min(size.0 - 1)) * 4;
        Vec3::from_array([0, 1, 2].map(|c| whole(lightmap.rgba[i + c])))
    };
    let (x, y, part) = (at.x as usize, at.y as usize, at.fract());
    let low = texel(x, y).lerp(texel(x + 1, y), part.x);
    let high = texel(x, y + 1).lerp(texel(x + 1, y + 1), part.x);
    low.lerp(high, part.y)
}

/// IEEE half-float bits of a non-negative value (truncating the mantissa).
pub(crate) fn half(value: f32) -> u16 {
    let value = value.clamp(0., 65504.);
    if value < 6.103_515_6e-5 {
        return (value / 5.960_464_5e-8) as u16;
    }
    let bits = value.to_bits();
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    ((exponent as u32) << 10 | (bits >> 13) & 0x3ff) as u16
}

/// The value of non-negative half-float bits.
pub(crate) fn whole(bits: u16) -> f32 {
    let (exponent, mantissa) = (i32::from(bits >> 10) & 31, f32::from(bits & 0x3ff) / 1024.);
    match exponent {
        0 => mantissa * 2f32.powi(-14),
        _ => (1. + mantissa) * 2f32.powi(exponent - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::Shelf;

    #[test]
    fn what_comes_after_a_turn_leaves_the_pages_before_as_they_are() {
        let mut shelf = Shelf::default();
        assert_eq!(shelf.place((6, 6)), (0, (0, 0)));
        let before = shelf.heights.clone();
        shelf.turn();
        assert_eq!(shelf.heights, before, "no page without anything on it");
        assert_eq!(shelf.place((6, 30)), (1, (0, 0)));
        assert_eq!(shelf.place((6, 6)), (1, (8, 0)));
        assert_eq!(shelf.heights[0], before[0]);
    }
}
