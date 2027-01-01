//! The map's own baked light where an extension's changes reach it: light that a new opening
//! lets through or a new brush or door keeps out, light of new lamps and off new faces, and the
//! shadows of static props that are gone. Everything else keeps the light it was compiled with,
//! and what changes keeps it too, less what came before and more what comes now.

use super::again::{FaceSum, Trail};
use super::cull::Extent;
use super::doors::{Open, Solved};
use super::inputs::Sum;
use super::layers::{self, Key, Layer};
use super::lights::Light;
use super::packed::{Packed, Texels, fields};
use super::page::{self, Normals, Shelf, Texel};
pub(super) use super::scene::Changed;
use super::scene::{FAR, Scene};
use super::{ALL, Counts, Gather, add, out, shine};
use crate::circuits::FIRST_STYLE;
use crate::geometry::Aabb;
use glam::{Vec2, Vec3};
use hl2_map_edit::baked;
use modkit_core::{Brush, Lightmap, StyledLightmap, Surface, Vertex, World};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;

/// How far from a change the light off faces is looked at again; its shadow from the sun is
/// followed as far as it falls.
pub(super) const REACH: f32 = 512.;
/// A change smaller than this share of the light, or than this much, does not show.
const SHOWS: (f32, f32) = (0.02, 0.004);
/// Of so many looks, one tells whether a texel sees a change at all.
const SPARSE: usize = 4;
/// How far off its ground light is looked for, for terrain.
const PUSH: f32 = 1.;

/// The map before an extension's file changed it, as far as its light needs it.
#[derive(Default)]
pub(crate) struct Before {
    pub(super) brushes: Vec<Brush>,
    pub(super) materials: Vec<Vec<String>>,
    pub(crate) surfaces: Vec<Surface>,
    pub(super) removed: BTreeSet<usize>,
    /// How many surfaces and entities there were: those after them are added.
    pub(super) count: (usize, usize),
    /// How many ambient volumes there were.
    pub(super) volumes: usize,
    /// The faces lent of brush entities that were there, by their places among the world's.
    pub(super) standing: std::ops::Range<usize>,
    /// The file is a style: what was there gets the light of its lamps.
    pub(super) style: bool,
    /// How much dimmer than the map's the light it changes is: what shows on it is fainter.
    pub(crate) dim: Vec3,
}

impl Before {
    /// `relights`: the file changes what is solid or shines, not static props and other
    /// materials alone.
    pub(crate) fn new(world: &World, relights: bool) -> Self {
        let removed = world.removed_static_props.clone();
        let count = (world.surfaces.len(), world.entities.len());
        let volumes = world.ambient_volumes.len();
        let surfaces = world.surfaces.clone();
        let dim = world.light_tint.map_or(Vec3::ONE, Vec3::from_array);
        match relights {
            true => Self {
                brushes: world.brushes.clone(),
                materials: world.brush_side_materials.clone(),
                surfaces,
                removed,
                count,
                volumes,
                standing: 0..0,
                style: false,
                dim,
            },
            false => Self {
                surfaces,
                removed,
                count,
                volumes,
                dim,
                ..Self::default()
            },
        }
    }

    /// Has the faces that `standing::lend` put at `first` be there before too.
    pub(crate) fn stand(&mut self, faces: &[Surface], first: usize) {
        self.surfaces.extend_from_slice(faces);
        self.standing = first..first + faces.len();
        self.style = true;
    }

    /// Takes the lent faces out of both again.
    pub(crate) fn end_standing(&mut self, world: &mut World) {
        let lent = std::mem::take(&mut self.standing);
        self.surfaces.truncate(self.surfaces.len() - lent.len());
        world.surfaces.drain(lent);
    }

    /// How many entities there were.
    pub(crate) fn entities(&self) -> usize {
        self.count.1
    }

    /// Whether the file can not have changed any light.
    pub(crate) fn is_same(&self, world: &World) -> bool {
        self.brushes.is_empty() && self.removed(world).is_empty()
    }

    /// The static props taken out since.
    fn removed(&self, world: &World) -> Vec<usize> {
        let now = world.removed_static_props.difference(&self.removed);
        now.copied().collect()
    }
}

/// A map face whose light changed: the triangles it has, and the texels they use on their page
/// with the light they have now.
pub(super) struct Patch {
    pub(super) surface: usize,
    triangles: Vec<usize>,
    page: usize,
    from: (usize, usize),
    pub(super) texels: (usize, usize),
    light: Texels,
    /// All its light by style, if some of it is switched.
    layers: Vec<Layer>,
}
fields!(Patch {
    surface,
    triangles,
    page,
    from,
    texels,
    light,
    layers
});

/// Those of circuits and of light through doors.
fn switched(layers: &[Layer]) -> Vec<&Layer> {
    let own = layers.iter().filter(|l| l.style >= FIRST_STYLE);
    own.collect()
}

impl Patch {
    fn of(face: &Face, light: Vec<Texel>) -> Self {
        Self {
            surface: face.surface,
            triangles: face.triangles.clone(),
            page: face.page,
            from: face.from,
            texels: face.texels,
            light: Texels(light),
            layers: Vec::new(),
        }
    }

    pub(super) fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// Takes the layers it `had` in the last bake, each with the number that `style` gives it now.
    fn keep_layers(&mut self, had: &Self, mut style: impl FnMut(u16) -> u16) {
        let layers = had.layers.iter().map(|layer| Layer {
            style: style(layer.style),
            light: match layer.style {
                // All that burns steadily: what its face has.
                0 => self.light.0.clone(),
                _ => layer.light.clone(),
            },
        });
        self.layers = layers.collect();
        self.layers.sort_by_key(|layer| layer.style);
    }

    pub(super) fn styles(&self) -> impl Iterator<Item = u16> + '_ {
        self.layers.iter().map(|layer| layer.style)
    }

    /// Whether its light of circuits and through doors is what its face has.
    fn switched_as(&self, face: &Face) -> bool {
        layers::alike(&switched(&face.layers), &switched(&self.layers))
    }

    /// Takes the layers its face has, those of the extensions' styles as they are `found` now.
    fn switch(&mut self, face: &Face, found: Option<Vec<Layer>>) {
        let own = |layer: &&Layer| match layer.style {
            0 => face.compiled,
            style => style < FIRST_STYLE || found.is_none(),
        };
        self.layers = face.layers.iter().filter(own).cloned().collect();
        self.layers.extend(found.into_iter().flatten());
        if !face.compiled && !self.layers.is_empty() {
            let light = self.light.0.clone();
            self.layers.insert(0, Layer { style: 0, light });
        }
    }

    /// Writes its light where it is: a brush entity keeps its faces.
    pub(super) fn stay(&self, world: &mut World) {
        page::set(
            std::sync::Arc::make_mut(&mut world.lightmaps[self.page]),
            self.from,
            self.texels,
            &self.light.0,
        );
        if let Some(styled) = self.styled((self.page, self.from)) {
            let apart = |a: usize, w: usize, b: usize, x: usize| a + w <= b || b + x <= a;
            world.lightmap_styles.retain(|s| {
                s.page != self.page
                    || apart(s.x, s.width, self.from.0, self.texels.0)
                    || apart(s.y, s.height, self.from.1, self.texels.1)
            });
            world.lightmap_styles.push(styled);
        }
    }

    /// The record of its switched light on a page, with its first texel at a place.
    pub(super) fn styled(&self, place: (usize, (usize, usize))) -> Option<StyledLightmap> {
        let some = !self.layers.is_empty();
        some.then(|| layers::styled(&self.layers, place, self.texels))
    }

    /// Its triangles as a surface that is lit from `place` (a page and a corner) of the new
    /// `pages`, where it writes its light.
    pub(super) fn moved(
        &self,
        world: &World,
        (page, corner): (usize, (usize, usize)),
        (pages, base): (&mut [Lightmap], usize),
    ) -> Surface {
        page::put(&mut pages[page], corner, self.texels, &self.light.0);
        let surface = &world.surfaces[self.surface];
        let old = surface.lightmap.map(|p| page::size(&world.lightmaps[p]));
        let place = |(x, y): (usize, usize)| Vec2::new(x as f32, y as f32);
        let by = place(corner) + 1. - place(self.from);
        let triangles = surface.indices.as_chunks::<3>().0;
        let moved = self.triangles.iter().flat_map(|&n| triangles[n]).map(|i| {
            let mut v = surface.vertices[i as usize].clone();
            v.light_uv = (v.light_uv * old.unwrap_or(Vec2::ONE) + by) / page::size(&pages[page]);
            v
        });
        let vertices: Vec<_> = moved.collect();
        Surface {
            background: false,
            material: surface.material.clone(),
            indices: (0..vertices.len() as u32).collect(),
            vertices,
            lightmap: Some(base + page),
            flex_source: None,
        }
    }
}

/// Takes the patches' triangles out of the surfaces they were on.
pub(super) fn take_out(patches: &[&Patch], surfaces: &mut [Surface]) {
    let all = patches
        .iter()
        .map(|patch| (patch.surface, &patch.triangles));
    take_out_of(all, surfaces);
}

/// Takes triangles, by their numbers, out of each of these surfaces.
fn take_out_of<'a>(all: impl Iterator<Item = (usize, &'a Vec<usize>)>, surfaces: &mut [Surface]) {
    let mut gone = BTreeMap::<usize, HashSet<usize>>::new();
    for (surface, triangles) in all {
        gone.entry(surface).or_default().extend(triangles);
    }
    for (surface, gone) in gone {
        let indices = &mut surfaces[surface].indices;
        let all = indices.as_chunks::<3>().0.iter().enumerate();
        let kept = all.filter(|(n, _)| !gone.contains(n)).flat_map(|(_, t)| *t);
        *indices = kept.collect();
    }
}

/// One face of the map: triangles of a surface that share corners and their light there.
struct Face {
    surface: usize,
    triangles: Vec<usize>,
    corners: Vec<[Vec3; 3]>,
    normals: Normals,
    /// Of terrain, the corners again: with the normal of the ground around them, and their place
    /// among the page's texels for their light.
    ground: Vec<[Vertex; 3]>,
    page: usize,
    /// Its part of the page.
    from: (usize, usize),
    texels: (usize, usize),
    /// A point's place and that of one texel farther across and down.
    plane: (Vec3, Vec3, Vec3),
    bounds: Aabb,
    /// All its light by style, if some of it is switched, and whether that is the map compiler's:
    /// no change is followed in its light.
    layers: Vec<Layer>,
    compiled: bool,
}

impl Face {
    fn new(world: &World, surface: usize, triangles: Vec<usize>, hills: &Hills) -> Option<Self> {
        let s = &world.surfaces[surface];
        let page = s.lightmap?;
        let size = page::size(world.lightmaps.get(page)?);
        let all = s.indices.as_chunks::<3>().0;
        let at = |n: usize| all[n].map(|i| &s.vertices[i as usize]);
        let area = |n: &usize| {
            let [a, b, c] = at(*n).map(|v| v.position);
            (b - a).cross(c - a).length()
        };
        let largest = triangles.iter().max_by(|a, b| area(a).total_cmp(&area(b)));
        let [a, b, c] = at(*largest?);
        let texel = |v: &Vertex| v.light_uv * size - 0.5;
        let (s1, s2) = (texel(b) - texel(a), texel(c) - texel(a));
        let det = s1.perp_dot(s2);
        if det.abs() < 1e-3 {
            return None;
        }
        let (p, q) = (b.position - a.position, c.position - a.position);
        let (across, down) = ((p * s2.y - q * s1.y) / det, (q * s1.x - p * s2.x) / det);
        let origin = a.position - across * texel(a).x - down * texel(a).y;
        let uvs = triangles.iter().flat_map(|&n| at(n).map(texel));
        let (lo, hi) = uvs.fold((Vec2::MAX, Vec2::MIN), |(lo, hi), t| (lo.min(t), hi.max(t)));
        let last = size.as_uvec2() - 1;
        // Every texel its filtering reads, a little less than one it only touches.
        let lo = (lo + 0.01).floor().max(Vec2::ZERO).as_uvec2().min(last);
        let hi = (hi - 0.01)
            .ceil()
            .max(Vec2::ZERO)
            .as_uvec2()
            .clamp(lo, last);
        let corners: Vec<_> = triangles
            .iter()
            .map(|&n| at(n).map(|v| v.position))
            .collect();
        let hilly = |v: &Vertex| {
            Some(Vertex {
                normal: *hills.get(&place(v))?,
                light_uv: texel(v),
                ..v.clone()
            })
        };
        let hilly = |n: &usize| {
            let [a, b, c] = at(*n).map(hilly);
            Some([a?, b?, c?])
        };
        let ground = triangles.iter().map(hilly).collect::<Option<_>>();
        let all = corners.iter().flatten();
        let (min, max) = all.fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| {
            (lo.min(*p), hi.max(*p))
        });
        let texels = (hi - lo + 1).as_usizevec2();
        Some(Self {
            surface,
            normals: page::normals(Some([a, b, c]), a.normal),
            ground: ground.unwrap_or_default(),
            triangles,
            corners,
            page,
            from: (lo.x as usize, lo.y as usize),
            texels: (texels.x, texels.y),
            plane: (origin, across, down),
            bounds: Aabb { min, max },
            layers: Vec::new(),
            compiled: false,
        })
        .filter(|face| Shelf::takes(face.texels) && a.normal != Vec3::ZERO)
    }

    /// What it is and the light it has, wherever that is kept.
    fn sum(&self, world: &World, keys: &BTreeMap<u16, Key>) -> FaceSum {
        let plain = Sum::of(|sum| {
            let places = self.corners.iter().flatten().chain(&self.normals);
            places.for_each(|p| sum.place(*p));
            let corner = Vec2::new(self.from.0 as f32, self.from.1 as f32);
            for v in self.ground.iter().flatten() {
                sum.place(v.normal);
                sum.flat(v.light_uv - corner);
            }
            let (origin, across, down) = self.plane;
            let first = origin + across * corner.x + down * corner.y;
            [first, across, down].iter().for_each(|p| sum.place(*p));
            (self.texels, self.compiled).hash(sum);
            for n in self.numbers() {
                let light = self.light(world, n as usize);
                light.iter().for_each(|light| sum.place(*light));
            }
        });
        let whole = Sum::of(|sum| {
            plain.hash(sum);
            for layer in &self.layers {
                // Those of light through doors by the doors: their numbers may be others.
                match keys.get(&layer.style) {
                    Some(Key { of, open }) => (of, open.0).hash(sum),
                    None => layer.style.hash(sum),
                }
                let light = layer.light.iter().flatten();
                light.for_each(|light| sum.place(*light));
            }
        });
        FaceSum { whole, plain }
    }

    /// The parts that `cut` leaves of its triangles.
    fn cut(
        &self,
        world: &World,
        cut: impl Fn([Vertex; 3]) -> Vec<[Vertex; 3]>,
    ) -> Vec<[Vertex; 3]> {
        let surface = &world.surfaces[self.surface];
        let all = surface.indices.as_chunks::<3>().0;
        let whole = self.triangles.iter().map(|&n| all[n]);
        let whole = whole.map(|t| t.map(|i| surface.vertices[i as usize].clone()));
        whole.flat_map(cut).collect()
    }

    fn extent(&self) -> Extent {
        let flat = self.ground.is_empty();
        let plane = flat.then_some((self.corners[0][0], self.normals[0]));
        Extent::new(self.bounds, plane)
    }

    /// Its texels' numbers.
    fn numbers(&self) -> std::ops::Range<u32> {
        0..(self.texels.0 * self.texels.1) as u32
    }

    /// Where a texel lies among the page's, off its middle by `by`.
    fn spot(&self, n: usize, by: Vec2) -> Vec2 {
        let (x, y) = (n % self.texels.0, n / self.texels.0);
        Vec2::new((self.from.0 + x) as f32, (self.from.1 + y) as f32) + by
    }

    /// A point of a texel, off its middle by `by`, on the face's nearest triangle, a little in
    /// from its edge and off its plane.
    fn point(&self, n: usize, by: Vec2) -> Vec3 {
        if !self.ground.is_empty() {
            return self.on_ground(n, by).0;
        }
        let p = self.loose(n, by);
        let near = self.corners.iter().map(|t| (baked::closest(*t, p), t));
        let near =
            near.min_by(|(a, _), (b, _)| a.distance_squared(p).total_cmp(&b.distance_squared(p)));
        let (p, [a, b, c]) = near.expect("a triangle");
        let way = (a + b + c) / 3. - p;
        p + way.clamp_length_max(0.5) + self.normals[0] * 0.5
    }
    /// The same for a flat face, wherever the texel lies.
    fn loose(&self, n: usize, by: Vec2) -> Vec3 {
        let (spot, (origin, across, down)) = (self.spot(n, by), self.plane);
        origin + across * spot.x + down * spot.y
    }
    /// A point of a texel of terrain, a little off the ground, and the normals there.
    fn on_ground(&self, n: usize, by: Vec2) -> (Vec3, Normals) {
        let spot = self.spot(n, by);
        let weights = self.ground.iter().map(|t| {
            let [a, b, c] = t.each_ref().map(|v| v.light_uv - spot);
            let all = (b - a).perp_dot(c - a);
            let parts = [b.perp_dot(c), c.perp_dot(a), a.perp_dot(b)];
            (t, parts.map(|part| part / all))
        });
        let inside = |w: &[f32; 3]| w.iter().copied().fold(f32::MAX, f32::min);
        let weights = weights.filter(|(_, w)| w[0].is_finite());
        let nearest = weights.max_by(|a, b| inside(&a.1).total_cmp(&inside(&b.1)));
        let Some((triangle, w)) = nearest else {
            return (self.loose(n, by), self.normals);
        };
        let w = w.map(|w| w.max(0.));
        let mean = |of: fn(&Vertex) -> Vec3| {
            let parts = triangle.iter().zip(w).map(|(v, w)| of(v) * w);
            parts.sum::<Vec3>() / w.iter().sum::<f32>()
        };
        let normal = mean(|v| v.normal).normalize_or(self.normals[0]);
        let normals = page::normals(Some(triangle.each_ref()), normal);
        (mean(|v| v.position) + normal * PUSH, normals)
    }
    /// The middle of a texel, wherever it lies, off the face, and the normals there.
    fn middle(&self, n: usize) -> (Vec3, Normals) {
        match self.ground.is_empty() {
            true => {
                let p = self.loose(n, Vec2::ZERO) + self.normals[0] * 0.5;
                (p, self.normals)
            }
            false => self.on_ground(n, Vec2::ZERO),
        }
    }
    /// The light the texel has on its page.
    fn light(&self, world: &World, n: usize) -> Texel {
        let page = &world.lightmaps[self.page];
        let (x, y) = (
            self.from.0 + n % self.texels.0,
            self.from.1 + n / self.texels.0,
        );
        let at = (y * usize::from(page.width) + x) * 4;
        let read = |layer: &[u16]| Vec3::from_array([0, 1, 2].map(|c| page::whole(layer[at + c])));
        let plain = read(&page.rgba);
        match page.bump.as_deref() {
            Some([a, b, c]) => [plain, read(a), read(b), read(c)],
            None => [plain; 4],
        }
    }
}

/// A vertex by its place and its light's.
type Place = ([u32; 3], [u32; 2]);
/// The normal of the ground about each vertex of the terrain, whose own is that of the flat face
/// it was made from.
type Hills = HashMap<Place, Vec3>;

fn place(v: &Vertex) -> Place {
    let (p, t) = (v.position.to_array(), v.light_uv.to_array());
    (p.map(f32::to_bits), t.map(f32::to_bits))
}

fn hills(world: &World) -> Hills {
    // Neighbours meet to less than this.
    let joint = |p: Vec3| (p * 8.).round().as_ivec3();
    let mut sums = HashMap::<_, Vec3>::new();
    for surface in &world.terrain {
        for triangle in surface.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| &surface.vertices[i as usize]);
            let up = (b.position - a.position).cross(c.position - a.position);
            let up = up * up.dot(a.normal).signum();
            for v in [a, b, c] {
                *sums.entry(joint(v.position)).or_default() += up;
            }
        }
    }
    let vertices = world.terrain.iter().flat_map(|s| &s.vertices);
    let normal = |v: &Vertex| {
        let sum = sums.get(&joint(v.position)).copied().unwrap_or_default();
        sum.normalize_or(v.normal)
    };
    vertices.map(|v| (place(v), normal(v))).collect()
}

/// The map's lit faces but those of its 3D skybox.
fn faces(world: &World) -> Vec<Face> {
    faces_of(world, &hills(world), |_, surface| !surface.background)
}

/// The lit faces of the surfaces that `count`, by their number.
fn faces_of(world: &World, hills: &Hills, count: impl Fn(usize, &Surface) -> bool) -> Vec<Face> {
    let mut faces = Vec::new();
    for (n, surface) in world.surfaces.iter().enumerate() {
        let lit = surface.lightmap.is_some() && count(n, surface);
        if !lit || surface.vertices.first().is_none_or(|v| v.skin.is_some()) {
            continue;
        }
        let triangles = surface.indices.as_chunks::<3>().0;
        // Each triangle's number leads to the lowest of those it hangs together with.
        let mut first: Vec<usize> = (0..triangles.len()).collect();
        let mut seen = HashMap::new();
        for (t, corners) in triangles.iter().enumerate() {
            for &i in corners {
                let v = &surface.vertices[i as usize];
                let other = *seen.entry(place(v)).or_insert(t);
                let (a, b) = (root(&mut first, t), root(&mut first, other));
                first[a.max(b)] = a.min(b);
            }
        }
        let mut groups = BTreeMap::<usize, Vec<usize>>::new();
        for t in 0..triangles.len() {
            groups.entry(root(&mut first, t)).or_default().push(t);
        }
        let groups = groups.into_values();
        faces.extend(groups.filter_map(|g| Face::new(world, n, g, hills)));
    }
    for face in &mut faces {
        let switched = world.lightmap_styles.iter().find(|s| {
            let apart = |a: usize, w: usize, b: usize, x: usize| a + w <= b || b + x <= a;
            s.page == face.page
                && !apart(s.x, s.width, face.from.0, face.texels.0)
                && !apart(s.y, s.height, face.from.1, face.texels.1)
        });
        if let Some(switched) = switched {
            (face.layers, face.compiled) = layers::known(switched, face.from, face.texels);
        }
    }
    faces
}

fn root(first: &mut [usize], mut t: usize) -> usize {
    while first[t] != t {
        first[t] = first[first[t]];
        t = first[t];
    }
    t
}

/// What became of one texel.
#[derive(Clone)]
enum Now {
    Same,
    /// Inside something solid that was not there.
    Buried,
    Lit(Texel),
}

/// The world before the file, and where the file changes it.
pub(super) struct Was<'a> {
    scene: Scene<'a>,
    changed: Changed,
}

struct Relight<'a> {
    world: &'a World,
    gather: &'a Gather<'a>,
    before: Gather<'a>,
    changed: Changed,
    /// Every change and every added lamp.
    places: Vec<Aabb>,
    /// What does not show on a dark face: less where the light was dimmed.
    faint: f32,
    /// Light of the new faces, and all they have with doors open.
    plain: &'a [Vec3],
    solved: &'a Solved,
}

/// What may give a face other light than before.
struct Causes<'a> {
    /// The lamps that were added.
    added: Vec<&'a Light>,
    /// The lights that were there, and those of them with a change in their way.
    old: Vec<&'a Light>,
    blocked: Vec<&'a Light>,
    /// A change is near enough for light off faces.
    looks: bool,
    trail: &'a Trail,
}

impl Causes<'_> {
    /// Whether anything may. This alone says so, for faces and for their texels: what a texel
    /// has must not depend on what else its face is looked at for.
    fn any(&self) -> bool {
        self.looks || self.straight()
    }

    /// The same of light straight from lamps, which reach as far as they shine.
    fn straight(&self) -> bool {
        !self.added.is_empty() || !self.blocked.is_empty()
    }
}

impl Relight<'_> {
    fn causes<'c>(&'c self, face: &Face, trail: &'c Trail) -> Causes<'c> {
        let place = face.extent();
        let lights = self.gather.lights_at(&place);
        let (mut added, old): (Vec<_>, Vec<_>) = lights.into_iter().partition(|l| l.added);
        added.retain(|l| !self.gather.hidden(l, &place));
        let blocked = old.iter().copied();
        let blocked = blocked.filter(|l| self.changed.between(&l.shaft(&place)));
        Causes {
            added,
            blocked: blocked.collect(),
            old,
            looks: self.changed.within(place.bounds.expanded(REACH)),
            trail,
        }
    }

    fn texel(&self, (face, causes): (&Face, &Causes), n: usize) -> Now {
        let (p, normals) = &face.middle(n);
        let near = |b: &Aabb| p.clamp(b.min, b.max).distance_squared(*p) < REACH * REACH;
        let near = causes.looks && self.changed.boxes.iter().any(near);
        if !near && !causes.straight() {
            return Now::Same;
        }
        let points = self.gather.open(|by| face.point(n, by));
        if points.is_empty() {
            return match self.before.scene.buried(face.point(n, Vec2::ZERO)) {
                true => Now::Same,
                false => Now::Buried,
            };
        }
        let old = face.light(self.world, n);
        let shows =
            |change: Vec3| change.abs().max_element() > SHOWS.0 * old[0].max_element() + self.faint;
        let lamps = self.added(&causes.added, &points, normals);
        let change = self.change((&points, normals), causes, near);
        if !shows(lamps[0] + change[0]) {
            return Now::Same;
        }
        let mut now = old;
        if shows(change[0]) {
            let counts = Counts {
                trail: Some(causes.trail),
                ..ALL
            };
            let lit = (self.gather).gather_by((&points, normals), &causes.old, &counts);
            let all = self.gather.finish(&lit, normals, self.plain);
            for k in 0..4 {
                // What no longer comes may not have come before either, and what comes now may
                // have: a static prop's shadow is not all its pieces'.
                let changed = old[k] + change[k];
                now[k] = changed.clamp(old[k].min(all[k]), old[k].max(all[k]));
            }
        } else {
            (0..4).for_each(|k| now[k] = (now[k] + change[k]).max(Vec3::ZERO));
        }
        // A lamp that was added was surely not there before.
        (0..4).for_each(|k| now[k] += lamps[k]);
        match shows(now[0] - old[0]) {
            true => Now::Lit(now),
            false => Now::Same,
        }
    }

    /// The light straight from the lamps that were added.
    fn added(&self, lamps: &[&Light], points: &[Vec3], normals: &Normals) -> Texel {
        let mut sum = Texel::default();
        for light in lamps {
            let (now, _) = self.straight(light, points, normals);
            (0..4).for_each(|k| sum[k] += now[k]);
        }
        sum
    }

    /// The light straight from a lamp that was added, and more of it with doors open. Of a steady
    /// one there is none where none comes to the first point.
    fn straight(
        &self,
        light: &Light,
        points: &[Vec3],
        normals: &Normals,
    ) -> (Texel, Vec<(Open, Texel)>) {
        match light.style == 0 && light.arrive(points[0], (0., 0.)).is_none() {
            true => Default::default(),
            false => shine(light, &self.gather.scene, points, normals),
        }
    }

    /// What else comes now less what came before. `near`: light off faces is looked at too.
    fn change(&self, (points, normals): (&[Vec3], &Normals), causes: &Causes, near: bool) -> Texel {
        let (p, scene) = (points[0], &self.gather.scene);
        let mut change = Texel::default();
        for light in &causes.blocked {
            let Some(ray) = light.arrive(p, (0., 0.)) else {
                continue;
            };
            let limit = ray.source.map_or(FAR, |s| s.distance(p));
            if !self.changed.meets((p, ray.toward), limit) {
                continue;
            }
            let (now, _) = shine(light, scene, points, normals);
            let (was, _) = shine(light, &self.before.scene, points, normals);
            (0..4).for_each(|k| change[k] += now[k] - was[k]);
        }
        if !near {
            return change;
        }
        // Whether a look ends at a change or short of one: what is behind that is not seen,
        // then or now.
        let meets = |way: Vec3| {
            self.changed.meets((p, way), REACH) && {
                let end = self.before.scene.end(p, way);
                self.changed.meets((p, way), end.min(REACH))
            }
        };
        let ways = || {
            self.gather
                .looks
                .iter()
                .map(|look| (*look, out(normals[0], *look)))
        };
        // A change that none of every few looks meets is too small to show.
        if !ways().step_by(SPARSE).any(|(_, way)| meets(way)) {
            return change;
        }
        let weights = self.gather.weights(normals);
        for (look, way) in ways().filter(|(_, way)| meets(*way)) {
            let light = |scene: &Scene| {
                let noted = (Open::NO, Some(causes.trail));
                let (handed, _) = self.gather.handed(scene, (p, way), noted);
                let open = handed
                    .open
                    .map(|(texel, reflects)| self.plain[texel as usize] * reflects);
                handed.light + open.unwrap_or_default()
            };
            let more = light(scene) - light(&self.before.scene);
            add(&mut change, more, &weights, look);
        }
        change
    }

    fn patch(&self, face: &Face, now: &[Now]) -> Patch {
        let light = now.iter().enumerate().map(|(n, now)| match now {
            Now::Lit(light) => *light,
            Now::Same | Now::Buried => face.light(self.world, n),
        });
        let mut light: Vec<Texel> = light.collect();
        let buried = |n: usize| matches!(now[n], Now::Buried);
        super::uncover(&mut light, face.texels, buried, buried);
        Patch::of(face, light)
    }
}

mod anew;
mod edited;
mod lamps;
mod scratch;
pub(super) mod shade;
mod switch;
pub(super) use anew::changed;
pub(super) use edited::{Edits, edited, edits};
pub(super) use lamps::lamps;
pub(crate) use scratch::from_nothing;
#[cfg(test)]
mod tests;
