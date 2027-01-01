//! What of the last bake of a map file still holds after an edit, for the map's own faces. Each was
//! lit from what its rays met, so its light holds as long as nothing of that is another: no solid
//! in the way of its lamps, near enough for its looks or on their way, no lamp that reaches it, and
//! no face that one of them ended at. Nothing is corrected by differences: a face keeps what it
//! has or is lit anew from all of it, so errors do not add up.

use super::cull::Extent;
use super::doors::{Open, Solved};
use super::layers::Key;
use super::lights::Light;
use super::packed::{Packed, fields};
use super::relight::{Patch, REACH};
use super::scene::{Changed, Scene};
use super::things::{Things, alone};
use super::{SETTLED, Slot};
use crate::geometry::Aabb;
use glam::Vec3;
use modkit_core::World;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// The size of the cells that the ways of looks are kept in, and how far apart those are noted.
const CELL: f32 = 128.;
const STEP: f32 = 64.;
/// How many cells there are each way. Farther ones are the first again: a change there may have a
/// face lit anew for nothing, and none is missed.
const CELLS: [i32; 3] = [64, 64, 16];
const WORDS: usize = (CELLS[0] * CELLS[1] * CELLS[2]) as usize / 64;
/// A way that ends nowhere is noted this far, farther than any map goes.
const LONGEST: f32 = 40_000.;

fn cell(p: Vec3) -> [i32; 3] {
    (p / CELL).floor().as_ivec3().to_array()
}

fn number(cell: [i32; 3]) -> u16 {
    let [x, y, z]: [i32; 3] = std::array::from_fn(|k| cell[k].rem_euclid(CELLS[k]));
    ((z * CELLS[1] + y) * CELLS[0] + x) as u16
}

/// The cells that the noted places of any way through one of `boxes` are in.
fn cells(boxes: impl Iterator<Item = Aabb>) -> Vec<u64> {
    let mut cells = vec![0; WORDS];
    for b in boxes {
        let b = b.expanded(STEP / 2. + 1.);
        let (low, high) = (cell(b.min), cell(b.max));
        let span = |k: usize| low[k]..=high[k].min(low[k] + CELLS[k] - 1);
        for z in span(2) {
            for y in span(1) {
                for n in span(0).map(|x| number([x, y, z])) {
                    cells[usize::from(n / 64)] |= 1 << (n % 64);
                }
            }
        }
    }
    cells
}

/// The cells that the looks of a face went through.
#[derive(Default)]
pub(super) struct Trail(OnceLock<Box<[AtomicU64]>>);

impl Trail {
    /// Notes a way as far as it went.
    pub(super) fn note(&self, (from, along): (Vec3, Vec3), far: f32) {
        let cells = self.0.get_or_init(|| {
            let none = (0..WORDS).map(|_| AtomicU64::new(0));
            none.collect()
        });
        let far = far.clamp(0., LONGEST);
        for n in 0..=(far / STEP).ceil() as usize {
            let n = number(cell(from + along * (n as f32 * STEP).min(far)));
            let (word, bit) = (&cells[usize::from(n / 64)], 1 << (n % 64));
            // Most are noted already, and looking shares the word between cores.
            if word.load(Ordering::Relaxed) & bit == 0 {
                word.fetch_or(bit, Ordering::Relaxed);
            }
        }
    }

    /// Those, with the ones noted for texels that stay.
    fn cells(&self, before: &[u16]) -> Vec<u16> {
        let Some(words) = self.0.get() else {
            return before.to_vec();
        };
        for n in before {
            words[usize::from(n / 64)].fetch_or(1 << (n % 64), Ordering::Relaxed);
        }
        let cells = words.iter().enumerate().flat_map(|(w, word)| {
            let word = word.load(Ordering::Relaxed);
            let set = (0..64).filter(move |bit| word >> bit & 1 > 0);
            set.map(move |bit| (w * 64 + bit) as u16)
        });
        cells.collect()
    }
}

/// The light that the new faces had when it was last looked at.
#[derive(Default)]
pub(super) struct Shown {
    /// Each face, as a sum, and how many texels it has.
    slots: Vec<(u64, u32)>,
    /// What they show, and more of it with doors open.
    light: Solved,
}
fields!(Shown { slots, light });

/// Less than this is no change: what settling leaves open.
const NOISE: f32 = SETTLED / 2.;

impl Shown {
    pub(super) fn new(
        (world, scene): (&World, &Scene),
        slots: &[Slot],
        (plain, solved): (&[Vec3], &Solved),
    ) -> Self {
        let slots = slots
            .iter()
            .map(|s| (s.sum(world, scene), s.texels() as u32));
        Self {
            slots: slots.collect(),
            light: Solved {
                shut: plain.to_vec(),
                open: solved.open.clone(),
                faint: Vec::new(),
            },
        }
    }

    /// The number of each face and its texels, by its sum.
    fn places(&self) -> HashMap<u64, (usize, std::ops::Range<usize>)> {
        let all = self.firsts().enumerate();
        all.map(|(n, (sum, own))| (sum, (n, own))).collect()
    }

    /// Each face with its first texel.
    fn firsts(&self) -> impl Iterator<Item = (u64, std::ops::Range<usize>)> {
        self.slots.iter().scan(0, |first, (sum, count)| {
            let own = *first..*first + *count as usize;
            *first = own.end;
            Some((*sum, own))
        })
    }

    /// What they show, and each that doors add to it; one without light has no texels.
    fn layers(&self) -> impl Iterator<Item = &[Vec3]> {
        let open = self.light.open.iter().map(|(_, light)| &light[..]);
        std::iter::once(&self.light.shut[..]).chain(open)
    }

    /// Goes back to what the faces had `before` wherever that is the same but for noise, so that
    /// small changes do not add up unseen; gives the faces that changed, by number. `None`: other
    /// pairs of doors are followed.
    fn settle(&mut self, before: &Self) -> Option<Vec<usize>> {
        fn doors(own: &Shown) -> impl Iterator<Item = Open> {
            own.light.open.iter().map(|(open, _)| *open)
        }
        if !doors(self).eq(doors(before)) {
            return None;
        }
        let known: HashMap<_, _> = before.firsts().collect();
        let mut changed = Vec::new();
        let count = self.light.shut.len();
        for (n, (sum, own)) in self.firsts().collect::<Vec<_>>().into_iter().enumerate() {
            let Some(was) = known.get(&sum) else {
                // A new face, which is among the things too.
                continue;
            };
            let same = (self.layers().zip(before.layers())).all(|(now, before)| {
                let at = |all: &[Vec3], n: usize| all.get(n).copied().unwrap_or_default();
                let mut texels = own.clone().zip(was.clone());
                texels.all(|(n, m)| {
                    let change = at(now, n) - at(before, m);
                    change.abs().max_element() <= NOISE
                })
            });
            if !same {
                changed.push(n);
                continue;
            }
            self.light.shut[own.clone()].copy_from_slice(&before.light.shut[was.clone()]);
            for ((_, now), (_, before)) in self.light.open.iter_mut().zip(&before.light.open) {
                match (now.is_empty(), before.is_empty()) {
                    (_, false) => {
                        now.resize(count, Vec3::ZERO);
                        now[own.clone()].copy_from_slice(&before[was.clone()]);
                    }
                    (false, true) => now[own.clone()].fill(Vec3::ZERO),
                    (true, true) => {}
                }
            }
        }
        Some(changed)
    }
}

/// What became of a face's texels, and of how many in a row; none when all are the same.
pub(super) type Runs = Vec<(u8, u32)>;

/// What a face of the map is, with the light it has: all of it, and all but the switched.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct FaceSum {
    pub(super) whole: u64,
    pub(super) plain: u64,
}
fields!(FaceSum { whole, plain });

/// A face of the map that was looked at.
pub(super) struct Known {
    face: FaceSum,
    /// Those its looks went through.
    cells: Vec<u16>,
    pub(super) texels: Runs,
    /// The number of its patch.
    patch: Option<u32>,
}
fields!(Known {
    face,
    cells,
    texels,
    patch
});

impl Known {
    /// A face with what it was `before`, if it keeps any of that, and the looks and the state of
    /// what was lit anew.
    pub(super) fn new(
        (face, before): (FaceSum, Option<&Self>),
        (looks, texels): (&Trail, Option<Runs>),
        patch: Option<u32>,
    ) -> Self {
        let had = || before.map(|known| known.texels.clone());
        Self {
            face,
            cells: looks.cells(before.map_or(&[], |known| &known.cells)),
            texels: texels.or_else(had).unwrap_or_default(),
            patch,
        }
    }
}

/// What a bake leaves for the next one of the same file.
#[derive(Default)]
pub(super) struct Record {
    /// Of the world now and before the file.
    pub(super) things: Things,
    pub(super) lights: Vec<Light>,
    pub(super) faces: Vec<Known>,
    shown: Shown,
    /// The leaves of doors with a change near them.
    doors: Vec<Aabb>,
    /// The styles of all layers.
    numbers: Vec<(Key, u16)>,
}
fields!(Record {
    things,
    lights,
    faces,
    shown,
    doors,
    numbers
});

/// The last bake of a file and what is another since.
pub(super) struct Since<'a> {
    last: &'a Record,
    patches: &'a [Patch],
    faces: HashMap<u64, usize>,
    keys: HashMap<u16, Key>,
    solid: Changed,
    lights: Vec<Light>,
    /// Of everything that changed.
    cells: Vec<u64>,
    doors: Vec<Aabb>,
    /// Whether any door had a change near it, or has now, but not both.
    first: bool,
}

/// A face that may stay as it is.
pub(super) struct Candidate<'a> {
    pub(super) sum: u64,
    pub(super) place: &'a Extent,
    /// The lights that may reach it.
    pub(super) lights: &'a [&'a Light],
    /// It has light through doors.
    pub(super) passed: bool,
}

/// What a face keeps of the last bake, but for the light of these lamps, now or before.
pub(super) struct Stays<'a> {
    pub(super) known: &'a Known,
    pub(super) patch: Option<&'a Patch>,
    /// It had light through doors, or has.
    pub(super) passed: bool,
    pub(super) lamps: Vec<&'a Light>,
}

impl<'a> Since<'a> {
    /// Since the `last` bake, with its patches; `now` has no faces yet. `None` when all has to be
    /// baked. `places` are those of the new faces, `skybox` the space of the 3D skybox.
    pub(super) fn new(
        (last, patches): (&'a Record, &'a [Patch]),
        now: &mut Record,
        (places, skybox): (&[Aabb], Option<Aabb>),
    ) -> Option<Self> {
        let apart = now.things.apart(&last.things, skybox)?;
        let shown = now.shown.settle(&last.shown)?;
        let shown = shown.into_iter().map(|n| places[n]);
        Some(Self {
            cells: cells(apart.all().copied().chain(shown)),
            faces: (last.faces.iter().enumerate())
                .map(|(n, known)| (known.face.whole, n))
                .collect(),
            keys: last
                .numbers
                .iter()
                .map(|(key, style)| (*style, *key))
                .collect(),
            lights: alone(&now.lights, &last.lights),
            solid: Changed::of(apart.solid),
            doors: alone(&now.doors, &last.doors),
            first: now.doors.is_empty() != last.doors.is_empty(),
            last,
            patches,
        })
    }

    /// What a face keeps, if nothing but lamps that its light came from is another.
    pub(super) fn stays(&'a self, face: &Candidate) -> Option<Stays<'a>> {
        let known = &self.last.faces[*self.faces.get(&face.sum)?];
        let place = face.place;
        // Looks go only forward, but the points of its texels may be inside something.
        let near = place.bounds.expanded(REACH + Changed::NEAR);
        let close = place.bounds.expanded(CLOSE);
        let ahead = |b: &Aabb| {
            place.plane.is_none_or(|(p, normal)| {
                let corner = Vec3::select(normal.cmpgt(Vec3::ZERO), b.max, b.min);
                (corner - p).dot(normal) > -CLOSE
            })
        };
        let solid = |b: &Aabb| near.touches(*b) && (ahead(b) || close.touches(*b));
        let lamps = self.lights.iter().filter(|light| light.may_reach(place));
        let lamps: Vec<&Light> = lamps.collect();
        let shaded = |light: &&Light| self.solid.between(&light.shaft(place));
        let cell = |n: &u16| self.cells[usize::from(n / 64)] >> (n % 64) & 1 > 0;
        let patch = known.patch.map(|n| &self.patches[n as usize]);
        let steady = |style: u16| self.key(style).is_some_and(|key| key.of == 0);
        let passed = face.passed || patch.is_some_and(|patch| patch.styles().any(steady));
        let changed = self.solid.boxes.iter().any(solid)
            || lamps.iter().chain(face.lights).any(shaded)
            || passed && self.first
            || self.doors.iter().any(|leaf| near.touches(*leaf))
            || known.cells.iter().any(cell);
        (!changed).then_some(Stays {
            known,
            patch,
            passed,
            lamps,
        })
    }

    /// The key of a layer of the last bake, of light through doors.
    pub(super) fn key(&self, style: u16) -> Option<Key> {
        self.keys.get(&style).copied()
    }
}

/// How near a change may be to a texel to be at its points.
pub(super) const CLOSE: f32 = 24.;

impl Record {
    /// A bake whose faces are still to be lit.
    pub(super) fn new(
        (things, lights): (Things, Vec<Light>),
        shown: Shown,
        doors: Vec<Aabb>,
    ) -> Self {
        Self {
            things,
            lights,
            shown,
            doors,
            ..Self::default()
        }
    }

    /// What became of the faces, with the styles that layers have now.
    pub(super) fn with(self, faces: Vec<Known>, numbers: Vec<(Key, u16)>) -> Self {
        Self {
            faces,
            numbers,
            ..self
        }
    }

    /// The number of each new face and its texels, by its sum.
    pub(super) fn new_faces(&self) -> HashMap<u64, (usize, std::ops::Range<usize>)> {
        self.shown.places()
    }

    /// The faces of the map by one of their sums, each with the number of its patch.
    pub(super) fn map_faces(&self, sum: impl Fn(&FaceSum) -> u64) -> HashMap<u64, Option<usize>> {
        let faces = self.faces.iter();
        faces
            .map(|known| (sum(&known.face), known.patch.map(|n| n as usize)))
            .collect()
    }

    /// The styles of all layers.
    pub(super) fn numbers(&self) -> &[(Key, u16)] {
        &self.numbers
    }

    /// The lamps that are others than in the `last` bake, if nothing else is.
    pub(super) fn lamps_since(&self, last: &Self) -> Option<Vec<Light>> {
        (self.things == last.things).then(|| alone(&self.lights, &last.lights))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(at: [f32; 3]) -> Aabb {
        let at = Vec3::from(at);
        Aabb {
            min: at - 8.,
            max: at + 8.,
        }
    }

    const SEVEN: FaceSum = FaceSum { whole: 7, plain: 7 };

    /// One face at the origin, with looks through the cell of `seen`.
    fn bake(things: Things, seen: Option<[f32; 3]>, doors: Vec<Aabb>) -> Record {
        let trail = Trail::default();
        seen.iter()
            .for_each(|p| trail.note((Vec3::from(*p), Vec3::X), 0.));
        let face = Known::new((SEVEN, None), (&trail, None), None);
        let record = Record::new((things, Vec::new()), Shown::default(), doors);
        record.with(vec![face], Vec::new())
    }

    fn solid(at: [f32; 3]) -> Things {
        Things {
            solid: vec![(1, cube(at))],
            ..Things::default()
        }
    }

    /// Whether the face stays after a bake of these things: `None` when none can.
    fn stays(last: &Record, now: Things, (doors, passed): (&[Aabb], bool)) -> Option<bool> {
        let skybox = Some(cube([5000., 0., 0.]));
        let mut now = Record::new((now, Vec::new()), Shown::default(), doors.to_vec());
        let since = Since::new((last, &[]), &mut now, (&[], skybox))?;
        let place = Extent {
            bounds: cube([0.; 3]),
            face: cube([0.; 3]),
            plane: None,
        };
        let face = Candidate {
            sum: 7,
            place: &place,
            lights: &[],
            passed,
        };
        Some(since.stays(&face).is_some())
    }

    #[test]
    fn a_face_stays_unless_something_it_depends_on_is_another() {
        let none = (&[][..], false);
        let far = [3000., 3000., 0.];
        let last = bake(Things::default(), Some([3000., 0., 0.]), Vec::new());
        assert_eq!(stays(&last, Things::default(), none), Some(true));
        assert_eq!(stays(&last, solid(far), none), Some(true), "far off");
        assert_eq!(stays(&last, solid([300., 0., 0.]), none), Some(false));
        let edge = solid([530., 0., 0.]);
        assert_eq!(stays(&last, edge, none), Some(false), "as `Changed`");
        assert_eq!(
            stays(&last, solid([3000., 0., 0.]), none),
            Some(false),
            "seen"
        );
        assert_eq!(
            stays(&last, solid([5000., 0., 0.]), none),
            None,
            "the sky's"
        );
        let other = Things {
            rest: 1,
            ..Things::default()
        };
        assert_eq!(stays(&last, other, none), None);
        // A door that has a change near it now: near the face, or anywhere if light comes to it
        // through one.
        let (near, away) = ([cube([300., 0., 0.])], [cube(far)]);
        assert_eq!(stays(&last, Things::default(), (&near, false)), Some(false));
        assert_eq!(stays(&last, Things::default(), (&away, false)), Some(true));
        assert_eq!(stays(&last, Things::default(), (&away, true)), Some(false));
        let last = bake(Things::default(), None, away.to_vec());
        assert_eq!(stays(&last, Things::default(), (&away, true)), Some(true));
    }

    #[test]
    fn what_a_face_looked_through_is_known_after_a_part_of_it_was_lit_again() {
        let trail = |at: [f32; 3]| {
            let trail = Trail::default();
            trail.note((at.into(), Vec3::X), 0.);
            trail
        };
        let first = Known::new((SEVEN, None), (&trail([3000., 0., 0.]), None), None);
        let then = Known::new((SEVEN, Some(&first)), (&trail([0., 3000., 0.]), None), None);
        assert_eq!(then.cells.len(), 2);
        assert!(then.cells.contains(&first.cells[0]));
    }
}
