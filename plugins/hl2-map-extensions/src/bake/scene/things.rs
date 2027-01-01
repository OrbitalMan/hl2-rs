//! What a scene is made of, each thing as a sum with its place: two scenes with the same things
//! give every ray the same light.

use super::super::doors::Open;
use super::super::inputs::Sum;
use super::super::things::Things;
use super::super::{in_parallel, page};
use super::{Face, Glow, Scene, Solid};
use crate::geometry::Aabb;
use glam::Vec2;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

/// The texels of a part of a page: first and last, each way.
type Part = (glam::USizeVec2, glam::USizeVec2);

impl Scene<'_> {
    /// What stops light, and the faces that hand it on. Of the map's own the light is part of
    /// it, not of the new ones: that is not known yet. `rest`: the sum of all else.
    pub(in super::super) fn things(&self, rest: u64) -> Things {
        let solids = self.solids.iter().zip(&self.solid_boxes);
        let solids = solids.map(|(own, b)| (own.thing(None), *b));
        let leaves = self.leaves.iter();
        let leaves = leaves.map(|(door, own, b)| (own.thing(Some(*door)), *b));
        let records: BTreeMap<usize, u64> = (self.passages.values().flatten())
            .map(|&n| (n, self.record(n)))
            .collect();
        let faces: Vec<&Face> = self.faces.iter().chain(&self.lamps).collect();
        let faces = in_parallel(&faces, |face| (self.face(face, &records), face.place()));
        Things {
            rest,
            solid: solids.chain(leaves).collect(),
            faces,
        }
    }

    /// The light through doors that a record of a face has.
    fn record(&self, n: usize) -> u64 {
        Sum::of(|sum| {
            for (style, light) in &self.world.lightmap_styles[n].styles {
                let Some(Open(doors)) = self.opens.get(style) else {
                    continue;
                };
                doors.hash(sum);
                for texel in light {
                    sum.place((*texel).into());
                }
            }
        })
    }

    fn face(&self, face: &Face, records: &BTreeMap<usize, u64>) -> u64 {
        Sum::of(|sum| {
            for p in face.corners.iter().chain([&face.normal, &face.reflects]) {
                sum.place(*p);
            }
            (face.shines.map(f32::to_bits), face.door, face.blocks).hash(sum);
            let Glow::Map { page, uv } = face.glow else {
                return sum.write_u8(1);
            };
            let Some(light) = self.world.lightmaps.get(page) else {
                return;
            };
            // Its own part of the page, with what is read beside it. Where that is says nothing.
            let size = page::size(light);
            let spots = uv.map(|uv| uv * size);
            let low = spots.into_iter().reduce(Vec2::min).unwrap_or_default();
            let high = spots.into_iter().reduce(Vec2::max).unwrap_or_default();
            let last = size.as_usizevec2() - 1;
            let low = (low - 0.5).floor().max(Vec2::ZERO).as_usizevec2().min(last);
            let high = (high + 0.5).ceil().max(Vec2::ZERO).as_usizevec2();
            let part: Part = (low, high.clamp(low, last));
            spots.iter().for_each(|p| sum.flat(*p - low.as_vec2()));
            for y in part.0.y..=part.1.y {
                let row = y * usize::from(light.width);
                sum.halves(&light.rgba[(row + low.x) * 4..][..(part.1.x - low.x + 1) * 4]);
            }
            for &n in self.passages.get(&page).into_iter().flatten() {
                let own = &self.world.lightmap_styles[n];
                let apart = own.x > part.1.x
                    || own.y > part.1.y
                    || own.x + own.width <= low.x
                    || own.y + own.height <= low.y;
                if !apart {
                    records[&n].hash(sum);
                }
            }
        })
    }

    /// The space the 3D skybox takes.
    pub(in super::super) fn skybox(&self) -> Option<Aabb> {
        self.skybox.as_ref().map(|(_, space)| *space)
    }
}

impl Solid {
    /// What it is, as a sum, for the leaf of a `door` with that.
    pub(super) fn thing(&self, door: Option<u16>) -> u64 {
        Sum::of(|sum| {
            self.sum(sum);
            let sky = self.sides.iter().map(|(_, _, sky)| *sky);
            sky.for_each(|sky| sky.hash(sum));
            (self.prop, door).hash(sum);
        })
    }
}

impl Face {
    /// The box it is found by.
    pub(super) fn place(&self) -> Aabb {
        let [a, b, c] = self.corners;
        Aabb {
            min: a.min(b).min(c) - 0.1,
            max: a.max(b).max(c) + 0.1,
        }
    }
}
