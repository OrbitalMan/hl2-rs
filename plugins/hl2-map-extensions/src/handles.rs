//! Door hardware is a bodygroup of a model door. On a brush leaf it is that same part of an
//! installed door's model, hung on the leaf, or boxes among the leaf's own faces.
//! A fixture's +x points in from the free edge and +z out of the leaf.
use crate::Catalog;
use crate::contents::Contents;
use crate::format::{EntityKit, Fixture, Hinge, LeafKit, MODEL_DOOR, Motion};
use crate::geometry::Aabb;
use crate::layout::WallOpening;
use crate::leaf::Leaf;
use crate::placed::{Frame, entity, span};
use crate::plan::PlacedOpening;
use glam::{EulerRot, Mat3, Vec3};
use hl2_map_edit::brush;
use modkit_core::{Entity, Surface, World};
use serde::Deserialize;

/// Where the hardware of the installed doors is: up from the bottom, and in from the free edge.
const UP: f32 = 44.;
const BACKSET: f32 = 4.2;

#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "serde_json::Value")]
pub enum Handle {
    Enabled(bool),
    Named(String),
    Custom(Settings),
}

// Keep the offending key in a malformed placement's diagnostic.
impl TryFrom<serde_json::Value> for Handle {
    type Error = String;

    fn try_from(value: serde_json::Value) -> Result<Self, String> {
        match value {
            serde_json::Value::Bool(on) => Ok(Self::Enabled(on)),
            serde_json::Value::String(name) => Ok(Self::Named(name)),
            other => serde_json::from_value(other)
                .map(Self::Custom)
                .map_err(|e| format!("handle: {e}")),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    fixture: Option<String>,
    at: Option<f32>,
    inset: Option<f32>,
    angle: Option<f32>,
    sides: Option<Sides>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Sides {
    Room,
    Other,
    Both,
}

#[derive(Clone, Debug)]
pub enum Hardware {
    None,
    Model(&'static str),
    Mounted(Mount),
}

#[derive(Clone, Debug)]
pub struct Mount {
    fixture: String,
    along: f32,
    inward: f32,
    angle: f32,
    sides: Sides,
    /// From its place to the edge at the hinges.
    room: f32,
}

impl Handle {
    pub(crate) fn check_model(&self, ids: &[String], catalog: &Catalog) -> Result<(), String> {
        let mut s = Settings::default();
        model(ids, catalog, self.apply(&mut s), &s).map(|_| ())
    }

    /// Each level overrides only the fields it names.
    fn apply(&self, settings: &mut Settings) -> bool {
        match self {
            Self::Enabled(on) => return *on,
            Self::Named(name) => settings.fixture = Some(name.clone()),
            Self::Custom(s) => {
                if s.fixture.is_some() {
                    settings.fixture.clone_from(&s.fixture);
                }
                settings.at = s.at.or(settings.at);
                settings.inset = s.inset.or(settings.inset);
                settings.angle = s.angle.or(settings.angle);
                settings.sides = s.sides.or(settings.sides);
            }
        }
        true
    }

    pub(crate) fn check(&self, catalog: &Catalog) -> Result<(), String> {
        let mut settings = Settings::default();
        self.apply(&mut settings);
        if let Some(name) = settings.fixture {
            fixture(catalog, &name)?;
        }
        Ok(())
    }
}

fn fixture<'a>(catalog: &'a Catalog, name: &str) -> Result<&'a Fixture, String> {
    let kit = catalog
        .fixture(name)
        .ok_or_else(|| format!("unknown handle fixture {name}"))?;
    let loose = |m: &EntityKit| {
        let solid = m.keyvalues.get("solid").is_none_or(|s| s != "0");
        m.classname == "prop_dynamic" && !solid
    };
    let mut models = kit.entities.iter().filter_map(|id| catalog.entity(id));
    if (kit.parts.is_empty() && kit.entities.is_empty())
        || !models.all(loose)
        || kit.light.is_some()
        || kit.parts.iter().any(|p| p.min[2] < 0.)
    {
        return Err(format!(
            "handle {name} needs only boxes on or above its surface and prop_dynamic with solid 0"
        ));
    }
    Ok(kit)
}

/// Whether a leaf gets a handle unasked: one painted on it is enough.
fn unpainted(leaf: Option<&LeafKit>) -> bool {
    let picture = leaf.and_then(|l| l.picture.as_ref());
    picture.is_none_or(|p| p.painted_handle.is_none())
}

impl Settings {
    /// Keeps a handle over the one painted on the leaf, whose picture is as big as the opening:
    /// its place was measured at the size the descriptor has.
    fn stretch(&mut self, c: &Contents, catalog: &Catalog) {
        let Some(kit) = catalog.opening(&c.id) else {
            return;
        };
        self.at = self.at.map(|at| at * c.height / kit.height);
        self.inset = self.inset.map(|inset| inset * c.width / kit.width);
    }
}

pub(crate) fn resolve(
    o: &WallOpening,
    c: &Contents,
    catalog: &Catalog,
) -> Result<Hardware, String> {
    let mut settings = Settings::default();
    let leaf = c.leaf.as_ref();
    let mut enabled = unpainted(leaf);
    let own = catalog.opening(&c.id).and_then(|k| k.handle.as_ref());
    let described = [leaf.and_then(|l| l.handle.as_ref()), own];
    for choice in described.into_iter().flatten() {
        enabled = choice.apply(&mut settings);
    }
    if let Some(leaf) = leaf.filter(|_| !unpainted(leaf)) {
        match leaf.motion.edge(o.hinge, o.slide) {
            Hinge::Left | Hinge::Right => settings.stretch(c, catalog),
            // What is painted there is not at the free edge.
            Hinge::Top | Hinge::Bottom => (enabled, settings) = (false, Settings::default()),
        }
    }
    if let Some(choice) = &o.handle {
        enabled = choice.apply(&mut settings);
    }
    let Some(kit) = leaf else {
        if own.is_none() && o.handle.is_none() {
            return Ok(Hardware::None);
        }
        return model(&c.entities, catalog, enabled, &settings);
    };
    if !enabled {
        return Ok(Hardware::None);
    }
    let window = catalog.window(&c.id).and_then(|w| w.frame.as_ref());
    let (default, inset, sides) = match (window, kit.motion) {
        (Some(frame), _) => ("handle.window", frame.width / 2., Sides::Room),
        (_, Motion::Slide(_)) => ("handle.pull", 2., Sides::Both),
        _ => ("handle.lever", BACKSET, Sides::Both),
    };
    let name = settings.fixture.as_deref().unwrap_or(default);
    fixture(catalog, name)?;
    let mut size = kit.size(c);
    if kit.paired {
        size.x /= 2.;
    }
    let edge = kit.motion.edge(o.hinge, o.slide);
    let (across, along) = match edge {
        Hinge::Left | Hinge::Right => (size.x, size.y),
        Hinge::Top | Hinge::Bottom => (size.y, size.x),
    };
    let upright = window.is_none() && matches!(edge, Hinge::Left | Hinge::Right);
    let usual = if upright { UP } else { along };
    let at = settings.at.unwrap_or(usual.min(along / 2.));
    let inset = settings.inset.unwrap_or(inset.min(across / 2.));
    let angle = settings.angle.unwrap_or(0.);
    if !(0. ..=along).contains(&at) || !(0. ..=across).contains(&inset) || !angle.is_finite() {
        return Err(format!(
            "{}: handle needs at 0..{along}, inset 0..{across} and a finite angle",
            c.id
        ));
    }
    Ok(Hardware::Mounted(Mount {
        fixture: name.to_owned(),
        along: at - along / 2.,
        inward: inset - across / 2.,
        angle: angle.to_radians(),
        sides: settings.sides.unwrap_or(sides),
        room: across - inset,
    }))
}

fn model(
    ids: &[String],
    catalog: &Catalog,
    enabled: bool,
    s: &Settings,
) -> Result<Hardware, String> {
    if !ids
        .iter()
        .filter_map(|id| catalog.entity(id))
        .any(|k| k.classname == MODEL_DOOR)
    {
        return Err("handle needs a moving leaf or a model door".into());
    }
    if s.at.is_some() || s.inset.is_some() || s.angle.is_some() || s.sides.is_some() {
        return Err("a model door fixes its handle position and sides".into());
    }
    let value = match s.fixture.as_deref().unwrap_or("lever") {
        "none" => "0",
        "lever" | "handle.lever" => "1",
        "push_bar" | "handle.push_bar" => "2",
        _ => return Err("model door handle must be none, lever or push_bar".into()),
    };
    Ok(Hardware::Model(if enabled { value } else { "0" }))
}

impl Hardware {
    pub(crate) fn select(&self, door: &mut Entity) {
        if let Self::Model(value) = self
            && door.class() == MODEL_DOOR
        {
            door.properties
                .retain(|(k, _)| !k.eq_ignore_ascii_case("hardware"));
            door.properties.push(("hardware".into(), value.to_string()));
        }
    }
}

/// Puts the handles of the opening at `slot` on its `leaf`, whose middle is `centre` from its
/// origin.
pub(crate) fn mount(
    slot: &PlacedOpening,
    (frame, name): (&Frame, &str),
    (leaf, centre): (&Leaf, Vec3),
    catalog: &Catalog,
    world: &mut World,
) {
    let Hardware::Mounted(mount) = &slot.opening.hardware else {
        return;
    };
    let Some(kit) = &slot.opening.leaf else {
        return;
    };
    let Some(fixture) = catalog.fixture(&mount.fixture) else {
        return;
    };
    let edge = kit
        .motion
        .edge(slot.choices.hinge, slot.choices.slide)
        .facing(frame.front);
    let front = frame.front.normal();
    let along = if edge.axis == 2 {
        Vec3::Z.cross(front)
    } else {
        Vec3::Z
    };
    let base = centre + edge.normal() * mount.inward + along * mount.along;
    let x = Mat3::from_axis_angle(front, -mount.angle) * edge.normal();
    let room = frame.room().normal();
    for (side, z) in [(Sides::Room, room), (Sides::Other, -room)] {
        if mount.sides == Sides::Both || mount.sides == side {
            let origin = base + z * (kit.thickness / 2.);
            let axes = Mat3::from_cols(x, z.cross(x), z);
            boxes(
                fixture,
                origin,
                axes,
                &mut world.brush_models[leaf.model].surfaces,
            );
            for model in fixture.entities.iter().filter_map(|id| catalog.entity(id)) {
                let mut handle = hung(model, name, (leaf.origin + origin, axes), mount.room);
                if kit.paired {
                    // Both leaves have the name; it goes with its own.
                    let nearest = ("parentnearest".to_owned(), "1".to_owned());
                    handle.properties.push(nearest);
                }
                world.entities.push(handle);
            }
        }
    }
}

/// A model of a handle on the leaf `door`, at `origin` of `axes`: +x to the hinges, +z out. What
/// is up on the model stays up, so it is mirrored where the hinges are on the other side.
fn hung(kit: &EntityKit, door: &str, (origin, axes): (Vec3, Mat3), room: f32) -> Entity {
    let mirrored = axes.y_axis.z < -1e-3;
    let up = if mirrored { -axes.y_axis } else { axes.y_axis };
    let own = |key: &str| kit.keyvalues.get(key).and_then(|v| v.parse::<f32>().ok());
    let mut scale = own("modelscale").unwrap_or(1.);
    // A bar longer than its leaf is wide is made to fit.
    let reach = kit.part.map_or(0., |p| p.reach(kit.yaw)) * scale;
    let fit = if reach > room { room / reach } else { 1. };
    scale *= fit;
    let [x, y, z] = kit.offset.map(|v| v * fit);
    let origin = origin + axes.x_axis * x + up * y + axes.z_axis * z;
    let yaw = if mirrored { -kit.yaw } else { kit.yaw };
    let turn = Mat3::from_cols(axes.z_axis, up.cross(axes.z_axis), up)
        * Mat3::from_rotation_z(yaw.to_radians());
    let (yaw, pitch, roll) = turn.to_euler(EulerRot::ZYX);
    let mut handle = entity(kit, &format!("{door}_handle"), origin, 0.);
    let mut set = |key: &str, value: String| crate::fixtures::set(&mut handle, key, &value);
    let angles = [pitch, yaw, roll].map(f32::to_degrees);
    set("angles", crate::placed::coordinates(angles));
    set("parentname", door.to_owned());
    if scale != 1. {
        set("modelscale", scale.to_string());
    }
    if let Some(part) = &kit.part {
        set(crate::model_part::KEY, part.text(mirrored));
    }
    handle
}

/// Append only the visible faces. The door's collision, contents and bounds are already set.
fn boxes(fixture: &Fixture, origin: Vec3, axes: Mat3, faces: &mut Vec<Surface>) {
    for part in &fixture.parts {
        let b = Aabb {
            min: part.min.into(),
            max: part.max.into(),
        };
        for side in brush::SIDES {
            let at = brush::side_at(b, side);
            if side.name() == "-z" && at == 0. {
                continue;
            }
            let picture = part.picture.as_ref().filter(|_| side.name() == "+z");
            let material = part.sides.get(side.name()).unwrap_or(&part.material);
            let material = picture.map_or(material, |p| &p.material);
            if !brush::is_shown(material) {
                continue;
            }
            let mut face = brush::face(material, (side, at), b, part.texture.into());
            if let Some(picture) = picture {
                span(&mut face, side, brush::side_rect(b, side), picture.shown());
            }
            for v in &mut face.vertices {
                v.position = origin + axes * v.position;
                v.normal = axes * v.normal;
            }
            faces.push(face);
        }
    }
}
