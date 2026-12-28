//! Water a file places (`waters`): a volume that players swim and things float in, whose level
//! rises and falls. In the world it is a `func_water_analog`, the brush entity that maps have for
//! such water: all of it moves, and what is below the floor is not seen.

use crate::Catalog;
use crate::format::{Circuit, MapExtension};
use crate::geometry::{Aabb, Facing, box_face};
use modkit_core::look::Look;
use modkit_core::{BrushModel, Entity, World};
use serde::Deserialize;
use std::collections::BTreeMap;

const CLASS: &str = "func_water_analog";
/// Source SDK `public/bspflags.h`.
const CONTENTS_WATER: u32 = 0x20;
/// The least that a volume is deep, and that a level that moves does.
const LEAST: f32 = 1.;
const SPEED: f32 = 20.;

/// A kind of water: what its surface shows from above and from below.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaterKit {
    pub id: String,
    /// An installed Water material, and the one that an eye in the water sees by.
    surface: String,
    under: String,
    /// World units per repeat of the waves.
    repeat: f32,
    #[serde(flatten)]
    look: WaterLook,
}

/// What may be different about a kind, and about one that is placed.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub(crate) struct WaterLook {
    /// Colours what is seen through the surface.
    tint: Option<[u8; 3]>,
    /// The colour of the deep.
    fog: Option<[u8; 3]>,
    /// How far one sees in it, in units.
    clarity: Option<f32>,
    /// Times the waves of the material.
    waves: Option<f32>,
}

impl WaterLook {
    fn look(self) -> Look {
        Look {
            tint: self.tint,
            fog: self.fog,
            clarity: self.clarity,
            waves: self.waves,
            ..Look::default()
        }
    }
}

impl WaterKit {
    pub(crate) fn check(&self) -> Result<(), String> {
        if !(self.repeat.is_finite() && self.repeat >= 1.) {
            return Err(format!("repeat {}: must be 1 or more", self.repeat));
        }
        self.look.look().check()
    }

    /// Each material, and whether it is the one seen from above.
    #[cfg(test)]
    pub(crate) fn materials(&self) -> [(&str, bool); 2] {
        [(&self.surface, true), (&self.under, false)]
    }
}

/// Water in the map.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Water {
    /// Its name for outputs and the console.
    water_id: String,
    /// The kind of water.
    water: String,
    /// The box it fills at its highest level.
    min: [f32; 3],
    max: [f32; 3],
    /// Its lowest level, as a height in the map; without one it stays at the highest.
    low: Option<f32>,
    /// The level it starts at; without one the highest, or what its circuit says.
    level: Option<f32>,
    /// How fast the level changes, in units a second.
    speed: Option<f32>,
    /// On, the water rises to its highest level; off, it falls to its lowest.
    circuit: Option<String>,
    #[serde(flatten)]
    look: WaterLook,
}

impl Water {
    fn bounds(&self) -> Aabb {
        Aabb::from_bounds([self.min, self.max])
    }

    fn low(&self) -> f32 {
        self.low.unwrap_or(self.max[2])
    }

    fn check(&self, catalog: &Catalog, file: &MapExtension) -> Result<(), String> {
        crate::circuits::check_name(&self.water_id).map_err(|e| e.replacen("circuit ", "", 1))?;
        if catalog.water(&self.water).is_none() {
            return Err(format!("unknown water {}", self.water));
        }
        let b = self.bounds();
        if !(b.min.is_finite() && b.max.is_finite() && (b.max - b.min).min_element() >= LEAST) {
            return Err("min and max are not the corners of a box".into());
        }
        let (low, high) = (self.low(), b.max.z);
        if !(low >= b.min.z && low <= high) {
            return Err(format!("low {low} is not from {} to {high}", b.min.z));
        }
        if let Some(level) = self.level.filter(|l| !(*l >= low && *l <= high)) {
            return Err(format!("level {level} is not from low {low} to {high}"));
        }
        if let Some(speed) = self.speed.filter(|s| !(s.is_finite() && *s > 0.)) {
            return Err(format!("speed {speed}: must be over 0"));
        }
        if let Some(name) = &self.circuit {
            if !file.circuits.contains_key(name) {
                return Err(format!("unknown circuit {name}"));
            }
            if self.level.is_some() {
                return Err("its circuit says at which level it starts".into());
            }
            if high - low < LEAST {
                return Err("a circuit has nothing to move without a lower low".into());
            }
        }
        self.look.look().check()
    }

    /// Its entity and what it is made of, in `world`. `lit`: whether its circuit is on.
    fn add(&self, kit: &WaterKit, lit: Option<bool>, world: &mut World) {
        let b = self.bounds();
        let high = b.max.z;
        let moves = high - self.low();
        let start = match (self.level, lit) {
            (Some(level), _) if moves > 0. => (level - self.low()) / moves,
            (_, Some(false)) => 0.,
            _ => 1.,
        };
        // Where a movelinear stands in the map is where it starts.
        let top = ((b.min + b.max).truncate() / 2.).extend(self.low() + moves * start);
        let own = Aabb {
            min: b.min - top.with_z(high),
            max: b.max - top.with_z(high),
        };
        let look = kit.look.look().under(self.look.look());
        let face = |material: &str, sign| {
            let facing = Facing { axis: 2, sign };
            let mut face = box_face(&look.name(material), facing, own.max.z, own, kit.repeat);
            face.lightmap = None;
            face
        };
        let id = world.brush_models.iter().map(|m| m.id).max().unwrap_or(0) + 1;
        world.brush_models.push(BrushModel {
            id,
            surfaces: vec![face(&kit.surface, 1.), face(&kit.under, -1.)],
            brushes: vec![own.brush(CONTENTS_WATER)],
            mins: own.min,
            maxs: own.max,
        });
        let mut keys = vec![
            ("classname", CLASS.to_owned()),
            ("targetname", self.water_id.clone()),
            ("model", format!("*{id}")),
            ("origin", format!("{} {} {}", top.x, top.y, top.z)),
            ("movedir", "-90 0 0".to_owned()),
            // Without a distance it would move by its own height.
            ("movedistance", moves.max(0.01).to_string()),
            ("startposition", start.to_string()),
            ("speed", self.speed.unwrap_or(SPEED).to_string()),
        ];
        let circuit = self.circuit.iter().cloned();
        keys.extend(circuit.map(|name| (crate::circuits::KEY, name)));
        let properties = keys.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        world.entities.push(Entity { properties });
    }
}

/// What moves an entity that is water as its circuit goes on, and off.
pub(crate) fn inputs(entity: &Entity) -> Option<[&'static str; 2]> {
    (entity.class() == CLASS).then_some(["Open", "Close"])
}

impl MapExtension {
    pub(crate) fn check_waters(&self, catalog: &Catalog) -> Result<(), String> {
        for (n, water) in self.waters.iter().enumerate() {
            let named = |e: String| format!("water {}: {e}", water.water_id);
            water.check(catalog, self).map_err(named)?;
            let same = |other: &Water| other.water_id == water.water_id;
            if self.waters[..n].iter().any(same) {
                return Err(named("is there twice".into()));
            }
        }
        Ok(())
    }
}

/// Adds the waters of a file; returns how many.
pub(crate) fn place(
    waters: &[Water],
    circuits: &BTreeMap<String, Circuit>,
    catalog: &Catalog,
    world: &mut World,
) -> usize {
    let mut added = 0;
    for water in waters {
        if let Some(kit) = catalog.water(&water.water) {
            let circuit = water.circuit.as_ref().and_then(|name| circuits.get(name));
            water.add(kit, circuit.map(|c| c.on), world);
            added += 1;
        }
    }
    added
}
