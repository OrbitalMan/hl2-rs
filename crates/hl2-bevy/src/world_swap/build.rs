//! The worker's part of a swap: the map as an extension left it and as it would leave it now,
//! both built by the load's own steps, and the difference between them.
use super::entities::{
    Added, Lineup, NpcKind, baked_lamp, complete_own, dress_citizens, line_up, live_goal_class,
    live_own, load_decal, refused,
};
use super::outdoors::{self, Outdoors};
use super::pages::{ChangedPages, Pages, changed_pages, number_pages};
use super::ropes;
use super::triangles::Triangles;
use super::version::{Base, Kept, Key, Version};
use crate::assets::{
    DecalLayer,
    envmap_select::{Reflection, set_strength, strength_of},
    late_models::{Gibs, finish_models, model_materials},
    work::Cancellation,
};
use crate::audio::{late::PreparedLateAudio, preparation, reuse::AudioReuse};
use crate::gameplay::world_swap::brush_model_id;
use crate::rendering::portal_windows::PortalWindows;
use crate::runtime_materials::{self, Loaded};
use anyhow::{Context, Result, bail};
use modkit_core::{
    Brush, BrushModel, BrushSet, Entity, ModelInstance, Surface, World,
    world_extension::WorldExtension,
};
use source_assets::{bsp::Bsp, vpk::Vfs};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub(super) type Extensions = Vec<Arc<dyn WorldExtension>>;

/// What the worker needs of the running map.
pub(super) struct Input {
    pub(super) vfs: Arc<Vfs>,
    /// Game folder and map.
    pub(super) name: (String, String),
    /// The extensions as the running map has them, and as it should.
    pub(super) versions: [Extensions; 2],
    /// The live number of each lightmap page the extensions added; `None` after a load, which
    /// keeps the order they came in.
    pub(super) pages: Option<Vec<usize>>,
    pub(super) live_pages: usize,
    /// The live ids of the extensions' entities, as `pages`.
    pub(super) entities: Option<Vec<usize>>,
    /// The live overlays: a swap leaves those of the new version, whatever is there.
    pub(super) overlays: Vec<Surface>,
    /// Live entities destroyed in play that should come back.
    pub(super) lost: BTreeSet<usize>,
    pub(super) root_lod: usize,
    pub(super) quality: (i32, bool, bool),
    /// Whether the map was loaded with a sun: what hides one is only read then.
    pub(super) sun: bool,
    /// Materials already in.
    pub(super) known: BTreeSet<String>,
    /// The NPCs on the running map that others can be copied from.
    pub(super) npcs: BTreeSet<NpcKind>,
    pub(super) waters: super::waters::Gone,
    pub(super) waves: BTreeSet<String>,
    pub(super) audio: Arc<AudioReuse>,
    pub(super) ladder_cues: BTreeSet<String>,
    /// The running map's version, from the swap that made it.
    pub(super) kept: Option<Arc<Kept>>,
}

/// Triangles to add, under one surface key.
pub(crate) struct NewFaces {
    pub(crate) surface: Surface,
    /// Where the cubemap a static prop's faces reflect was built.
    pub(crate) probe: Option<glam::Vec3>,
    pub(crate) layer: Option<DecalLayer>,
}

/// The difference, in the live map's numbering, and the new version's own data.
pub(crate) struct Prepared {
    /// The new version's brushes, openings and provenance, and the tables of models it needs;
    /// its surfaces, entities and lightmaps are in the fields below.
    pub(crate) world: World,
    /// `None` when they are those of before.
    pub(crate) brushes: Option<BrushSet>,
    pub(crate) removed: Triangles,
    pub(crate) added: Vec<NewFaces>,
    /// The live overlays that change, by their places; those past the last are new.
    pub(crate) overlays: Vec<(usize, Surface)>,
    /// The map's own lightmap pages and entities.
    pub(crate) base_pages: usize,
    pub(crate) base_entities: usize,
    /// The live number of each page the extensions add now; the new ones follow the last.
    pub(crate) pages: Vec<usize>,
    pub(crate) new_pages: Pages,
    /// The live pages that stay and have other light: the map's own (as by day and by night),
    /// and those of the extensions with the same faces on them.
    pub(crate) relit_pages: ChangedPages,
    /// Classes of the entities before, to check the live ones by.
    pub(crate) before: Vec<String>,
    pub(crate) entities: Vec<Added>,
    pub(crate) lineup: Lineup,
    /// The map's own entities that go.
    pub(crate) emptied: Vec<usize>,
    /// Those that were gone and come back, by their places in the map.
    pub(crate) returning: Vec<(usize, Added)>,
    /// The map's own brush models that show other materials, with those of their surfaces.
    pub(crate) repainted: Repainted,
    /// The map's own sky, sun, fog and shadows.
    pub(crate) outdoors: Outdoors,
    pub(super) ropes: Option<ropes::Change>,
    /// How the materials reflect whose strength changed.
    pub(crate) retuned: BTreeMap<String, Reflection>,
    /// Static props: those that go, and those that come.
    pub(crate) props: [Vec<ModelInstance>; 2],
    pub(crate) materials: BTreeMap<String, Loaded>,
    pub(crate) gibs: Gibs,
    pub(crate) audio: PreparedLateAudio,
    /// This version, to keep once it is in.
    pub(super) kept: Option<Arc<Kept>>,
}

/// Whether the light of a place differs so much that one sees it: by a tenth, and more than shows
/// in the dark. The coarse light that stands in for a finished one often does not, and each prop
/// that is drawn anew holds up the game.
fn seen_apart(a: &[glam::Vec3; 6], b: &[glam::Vec3; 6]) -> bool {
    std::iter::zip(a, b).any(|(a, b)| {
        let most = a.max(*b).max_element();
        (*a - *b).abs().max_element() > 0.1 * most + 0.004
    })
}

/// The static props whose look or light differs, by their places.
fn relooked(old: &World, new: &World) -> BTreeSet<usize> {
    let same_lights = match (&old.lighting, &new.lighting) {
        (Some(a), Some(b)) => a.lights == b.lights,
        (a, b) => a.is_none() == b.is_none(),
    };
    // Without a tint their light is as compiled, and not that of the lights and samples.
    let by_record = new.light_tint.is_some();
    let all = old.light_tint != new.light_tint || by_record && !same_lights;
    let samples = |world: &World, at| {
        let lighting = world.lighting.as_deref()?;
        let at = lighting.open_sample(at);
        Some(lighting.leaf_ambient(lighting.leaf_at(at)?, at))
    };
    let apart = |at| match (samples(old, at), samples(new, at)) {
        (Some(a), Some(b)) => seen_apart(&a, &b),
        (a, b) => a != b,
    };
    let re_lit = |at| all || by_record && apart(at);
    let props = std::iter::zip(&old.model_instances, &new.model_instances).enumerate();
    let differ =
        props.filter(|(_, (a, b))| a.look != b.look || a.entity.is_none() && re_lit(a.origin));
    differ.map(|(i, _)| i).collect()
}

fn same_brush(a: &Brush, b: &Brush) -> bool {
    let plane = |p: &modkit_core::Plane| (p.normal, p.distance);
    a.contents == b.contents && a.planes.iter().map(plane).eq(b.planes.iter().map(plane))
}

/// Whether brush `index` is in both worlds and collides and sounds the same.
pub(super) fn unchanged(a: &World, b: &World, index: usize) -> bool {
    let brushes = a.brushes.get(index).zip(b.brushes.get(index));
    brushes.is_some_and(|(a, b)| same_brush(a, b))
        && a.brush_side_materials.get(index) == b.brush_side_materials.get(index)
}

/// The materials of brush models' surfaces, in order, by the model's id.
pub(crate) type Repainted = BTreeMap<usize, Vec<String>>;

/// The map's own entities that go and that come back, by their places, and its own brush models
/// that are painted otherwise.
#[derive(Debug, Default, PartialEq)]
struct OwnChanges {
    emptied: Vec<usize>,
    returning: Vec<usize>,
    /// Those that say otherwise and stay (`outdoors`).
    changed: Vec<usize>,
    repainted: Repainted,
}

/// Refuses what the live map derives once per load and no swap follows; returns the map's own
/// entities that go or come back.
fn check_base(old: &World, new: &World) -> Result<OwnChanges> {
    let (a, b) = (&old.water_brushes, &new.water_brushes);
    if a.len() != b.len() || !a.iter().zip(b).all(|(a, b)| same_brush(a, b)) {
        bail!("water brushes change");
    }
    let entities = old.entities.iter().zip(&new.entities);
    // A load decal or a lamp that changes, goes or comes back is all in the faces and their light.
    let baked = |e: &Entity| load_decal(e) || baked_lamp(e);
    let gone = |e: &Entity| baked(e) || e.class() == "info_null";
    let faces_only = |a: &Entity, b: &Entity| (baked(a) || baked(b)) && gone(a) && gone(b);
    let changed = entities
        .enumerate()
        .filter(|(_, (a, b))| a.properties != b.properties && !faces_only(a, b));
    let mut own = OwnChanges::default();
    for (id, (before, after)) in changed {
        if outdoors::follows(before, after) {
            own.changed.push(id);
            continue;
        }
        if follow_goal(&mut own, id, (before, after)) {
            continue;
        }
        // It removes itself as it spawns (Source SDK `game/server/subs.cpp`, `CNullEntity`).
        let whole = match (before.class(), after.class()) {
            (_, "info_null") => {
                own.emptied.push(id);
                before
            }
            ("info_null", _) => {
                own.returning.push(id);
                after
            }
            _ => bail!("the map's own entities change"),
        };
        if !live_own(whole, before.class() == "info_null") {
            bail!("a {} of the map goes or comes back", whole.class());
        }
        let name = whole.get("targetname").filter(|name| !name.is_empty());
        let follows = |e: &Entity| {
            let parent = e.get("parentname");
            name.zip(parent)
                .is_some_and(|(name, parent)| name.eq_ignore_ascii_case(parent))
        };
        if old.entities.iter().chain(&new.entities).any(follows) {
            bail!("an entity of the map with others on it goes or comes back");
        }
    }
    own.repainted = repainted(old, new)?;
    Ok(own)
}

/// A goal of the map that changes, goes or comes back is taken off and made anew; `false` for
/// anything else.
fn follow_goal(own: &mut OwnChanges, id: usize, (before, after): (&Entity, &Entity)) -> bool {
    let (was, is) = (before.class(), after.class());
    let goal = |class: &str| live_goal_class(class) || class == "info_null";
    if !goal(was) || !goal(is) || was == is && is == "info_null" {
        return false;
    }
    if was != "info_null" {
        own.emptied.push(id);
    }
    if is != "info_null" {
        own.returning.push(id);
    }
    true
}

/// The map's own brush models that `new` shows with other materials; refuses another shape.
fn repainted(old: &World, new: &World) -> Result<Repainted> {
    let materials = |m: &BrushModel| -> Vec<String> {
        let materials = m.surfaces.iter().map(|s| s.material.clone());
        materials.collect()
    };
    let shape = |m: &BrushModel| {
        let mut surfaces = m.surfaces.clone();
        surfaces.iter_mut().for_each(|s| s.material.clear());
        format!("{surfaces:?}{:?}", m.brushes)
    };
    let mut repainted = Repainted::new();
    for (a, b) in old.brush_models.iter().zip(&new.brush_models) {
        if shape(a) != shape(b) {
            bail!("the map's own brush entities change shape");
        }
        let now = materials(b);
        if materials(a) != now {
            repainted.insert(b.id, now);
        }
    }
    if !repainted.is_empty() {
        let windows = PortalWindows::from_world(new);
        let shows = |id: &usize| {
            let model = brush_model_id(new, *id);
            model.is_some_and(|model| repainted.contains_key(&model))
        };
        // Their draws have parts that only a load gives them.
        let alone = |id: usize| {
            let effect = new.entities[id].get("renderfx");
            new.background_entities.contains(&id)
                || windows.contains(id)
                || effect.is_some_and(|fx| !matches!(fx.trim(), "" | "0"))
        };
        let mut shown = (0..new.entities.len()).filter(shows);
        if let Some(id) = shown.find(|id| alone(*id)) {
            bail!(
                "a {} of the map with an effect or in its 3D skybox is painted",
                new.entities[id].class()
            );
        }
    }
    Ok(repainted)
}

/// Entity `id` of the map with its brush model, if any, to spawn on the running map.
fn own_entity(world: &World, id: usize) -> Result<Added> {
    let entity = world.entities[id].clone();
    let model = entity.get("model").and_then(|m| m.strip_prefix('*'));
    let model = model.and_then(|id| id.parse::<usize>().ok());
    let model = model.and_then(|id| world.brush_models.iter().find(|m| m.id == id));
    let mut brush = model.cloned();
    // Wound back, as those of the extensions.
    crate::assets::render_winding(brush.iter_mut().flat_map(|m| &mut m.surfaces));
    let instance = match brush.is_none() {
        true => world
            .model_instances
            .iter()
            .find(|i| i.entity == Some(id))
            .cloned(),
        false => None,
    };
    let added = Added {
        ambient: world.model_ambient.get(&id).cloned(),
        brush,
        instance,
        background: world.background_entities.contains(&id),
        entity,
    };
    if !complete_own(&added) {
        bail!("a {} of the map comes back", added.entity.class());
    }
    Ok(added)
}

/// The map's own entities at these places of the new version, to spawn on the running map.
fn own_entities(places: &[usize], new: &Version, map: &str) -> Result<Vec<(usize, Added)>> {
    let own = places.iter();
    let own = own.map(|&id| Ok((id, own_entity(&new.world, id)?)));
    let mut own = own.collect::<Result<Vec<_>>>()?;
    dress_citizens(&mut own, map, (&new.world.entities, &new.entities));
    Ok(own)
}

/// How the materials reflect whose strength is another now, by the names the map gives them. The
/// install finds those in play, so one that came in meanwhile follows too.
fn retuned(input: &Input, old: &World, new: &World) -> BTreeMap<String, Reflection> {
    let names = old.reflections.keys().chain(new.reflections.keys());
    let changed = names.filter(|name| old.reflections.get(*name) != new.reflections.get(*name));
    let changed = changed.map(|name| {
        let mut material = runtime_materials::load(&input.vfs, name, input.quality).material;
        if let Some(strength) = strength_of(&new.reflections, name) {
            set_strength(&mut material, strength);
        }
        (name.to_ascii_lowercase(), Reflection::of(&material))
    });
    changed.collect()
}

/// Both versions, and what they are of.
struct Versions {
    old: Version,
    new: Version,
    base: Base,
    /// `None` when both are the same: then nothing of the map file is needed.
    bsp: Option<Bsp>,
    kept: Option<Arc<Kept>>,
}

impl Versions {
    /// Builds only what is not kept.
    fn build(input: &Input, cancel: &Cancellation) -> Result<Self> {
        let [then, now] = &input.versions;
        let keys = [then, now].map(|version| Key::of(version, input));
        let kept = input.kept.as_ref();
        let kept = kept.filter(|kept| keys[0].as_ref() == Some(&kept.key));
        if let Some(kept) = kept.filter(|_| keys[0] == keys[1]) {
            let (game, map) = (&input.name.0, &input.name.1);
            now.iter().for_each(|e| e.stays(game, map));
            return Ok(Self {
                old: kept.version.clone(),
                new: kept.version.clone(),
                base: kept.base,
                bsp: None,
                kept: Some(kept.clone()),
            });
        }
        let map = &input.name.1;
        let bytes = input.vfs.read(&format!("maps/{map}.bsp"))?;
        let bytes = bytes.with_context(|| format!("maps/{map}.bsp not found"))?;
        let bsp = Bsp::parse_with(&bytes, input.quality.1)?;
        drop(bytes);
        let mut decoded = bsp.world(map)?;
        cancel.check()?;
        let base = Base::of(&decoded);
        let old = match kept {
            Some(kept) => {
                decoded.lighting.clone_from(&kept.lighting);
                kept.version.clone()
            }
            None => Version::new(decoded.clone(), input, then, &base)?,
        };
        let lighting = decoded.lighting.clone();
        let new = Version::new(decoded, input, now, &base)?;
        let [_, key] = keys;
        let kept = key.map(|key| {
            Arc::new(Kept {
                key,
                base,
                version: new.clone(),
                lighting,
            })
        });
        Ok(Self {
            old,
            new,
            base,
            bsp: Some(bsp),
            kept,
        })
    }
}

/// Builds the versions that are not kept and their difference; runs on a worker.
pub(super) fn prepare(input: &Input, cancel: &Cancellation) -> Result<Prepared> {
    let map = &input.name.1;
    let Versions {
        mut old,
        mut new,
        base,
        bsp,
        kept,
    } = Versions::build(input, cancel)?;
    let same = bsp.is_none();
    cancel.check()?;
    let mut relit_pages = changed_pages(&old.world, &new.world, base.pages);
    let own = match same {
        true => OwnChanges::default(),
        false => check_base(&old.world, &new.world)?,
    };
    let mut returning = own_entities(&own.returning, &new, map)?;
    let retuned = retuned(input, &old.world, &new.world);
    let live = (input.pages.clone(), base.pages, input.live_pages);
    let numbered = number_pages((&old, &new), live)?;
    relit_pages.extend(numbered.relit);
    let live_page = |own: &[usize], page: usize| match page.checked_sub(base.pages) {
        Some(i) => own[i],
        None => page,
    };
    old.renumber(&|page| live_page(&numbered.old, page));
    new.renumber(&|page| live_page(&numbered.new, page));
    let live_id = |i: usize| match &input.entities {
        Some(ids) => ids.get(i).copied(),
        None => Some(base.entities + i),
    };
    let is_lost = |i: &usize| live_id(*i).is_some_and(|id| input.lost.contains(&id));
    let lost: Vec<usize> = (0..old.entities.len()).filter(is_lost).collect();
    let lineup = line_up(&old.entities, &new.entities, &lost);
    if let Some(why) = refused(&new.entities, &lineup, (&input.npcs, &input.waters)) {
        bail!("{why}");
    }
    let come = std::iter::zip(&new.entities, &lineup.kept);
    let come = come.filter(|(_, kept)| kept.is_none()).map(|(e, _)| e);
    let outdoors = Outdoors::read(input, &new.world, &own.changed, come)?;
    let ropes = ropes::changed(
        &input.vfs,
        (&old.world, &old.entities),
        (&mut new.world, &new.entities),
        input.quality.0,
    );
    let before = old.entities.iter().map(|e| e.entity.class().to_owned());
    let before = before.collect();
    // Only its faces are compared from here on.
    old.world.brush_side_materials.clear();
    if same {
        for version in [&mut old, &mut new] {
            version.world.surfaces.clear();
            version.layered.clear();
        }
    }
    read_both_models(
        (&mut old, &mut new),
        input,
        bsp.as_ref(),
        &lineup,
        &mut returning,
    );
    drop(bsp);
    cancel.check()?;
    let (left, added) = new_faces(&old, &mut new);
    let overlays = new_overlays(&input.overlays, &std::mem::take(&mut new.world.overlays));
    let gibs = finish_models(&mut new.world, &input.vfs, input.root_lod);
    let painted = own.repainted.values().flatten();
    let materials = load_materials(input, &new, (&added, &returning, painted), &gibs);
    cancel.check()?;
    let audio = load_audio(input, &new.world);
    let props = [&mut old.world, &mut new.world].map(|w| std::mem::take(&mut w.model_instances));
    Ok(Prepared {
        brushes: (!same).then(|| BrushSet::new(new.world.brushes.clone())),
        world: new.world,
        removed: left,
        added,
        overlays,
        base_pages: base.pages,
        base_entities: base.entities,
        pages: numbered.new,
        new_pages: numbered.added,
        relit_pages,
        before,
        entities: new.entities,
        lineup,
        emptied: own.emptied,
        returning,
        repainted: own.repainted,
        outdoors,
        ropes,
        retuned,
        props,
        materials,
        gibs,
        audio,
        kept,
    })
}

/// Reads both versions' models for the swap, and puts the returning entities back
/// among the new version's entities. The caller drops `bsp` right after.
fn read_both_models(
    (old, new): (&mut Version, &mut Version),
    input: &Input,
    bsp: Option<&Bsp>,
    lineup: &Lineup,
    returning: &mut [(usize, Added)],
) {
    let removed = [&new.removed_props, &old.removed_props].map(Clone::clone);
    let fresh: Vec<usize> = lineup
        .kept
        .iter()
        .enumerate()
        .filter(|(_, k)| k.is_none())
        .map(|(i, _)| i)
        .collect();
    let relooked = relooked(&old.world, &new.world);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            crate::priority::set_current_thread(crate::priority::Priority::Background);
            old.read_models(input, bsp, (&removed[0], &relooked, &[]), &mut []);
        });
        new.read_models(input, bsp, (&removed[1], &relooked, &fresh), returning);
    });
    let back = returning.iter().map(|(_, added)| added.entity.clone());
    new.world.entities.extend(back);
}

/// Faces to remove and add, including triangles that merely change layer.
fn new_faces(old: &Version, new: &mut Version) -> (Triangles, Vec<NewFaces>) {
    let plain = old.world.surfaces.iter().map(|s| (s, None));
    let layered = old.layered.iter().map(|(s, layer)| (s, Some(*layer)));
    let mut left = Triangles::of_layers(plain.chain(layered));
    let probes = std::mem::take(&mut new.world.surface_cubemap_probes);
    let surfaces = std::mem::take(&mut new.world.surfaces).into_iter();
    let surfaces = surfaces.enumerate().map(|(i, surface)| NewFaces {
        surface,
        probe: probes.get(&i).copied(),
        layer: None,
    });
    let layered = std::mem::take(&mut new.layered).into_iter();
    let layered = layered.map(|(surface, layer)| NewFaces {
        surface,
        probe: None,
        layer: Some(layer),
    });
    let mut added = Vec::new();
    for mut faces in surfaces.chain(layered) {
        if let Some(rest) = left.take_layer(&faces.surface, faces.layer) {
            faces.surface = rest;
        }
        if !faces.surface.indices.is_empty() {
            added.push(faces);
        }
    }
    (left.of_any_color(), added)
}

/// What makes the `live` overlays those of the `new` version, which may list them otherwise.
fn new_overlays(live: &[Surface], new: &[Surface]) -> Vec<(usize, Surface)> {
    let mut missing = Triangles::of(new);
    let mut changed = Vec::new();
    for (i, surface) in live.iter().enumerate() {
        let stays = missing.take_shared(surface);
        let stays = stays.unwrap_or_else(|| Surface {
            indices: Vec::new(),
            ..surface.clone()
        });
        if stays.indices.len() != surface.indices.len() {
            changed.push((i, stays));
        }
    }
    let added = new
        .iter()
        .filter_map(|surface| missing.take_shared(surface));
    changed.extend((live.len()..).zip(added));
    changed
}

/// Reads the materials the new faces and models show that the map does not have yet.
fn load_materials<'a>(
    input: &Input,
    new: &Version,
    (added, returning, painted): (
        &[NewFaces],
        &[(usize, Added)],
        impl Iterator<Item = &'a String>,
    ),
    gibs: &Gibs,
) -> BTreeMap<String, Loaded> {
    let entities = new.entities.iter();
    let entities = entities.chain(returning.iter().map(|(_, added)| added));
    let models = entities.filter_map(|e| e.brush.as_ref());
    let faces = added.iter().map(|faces| &faces.surface);
    let faces = faces.chain(models.flat_map(|m| &m.surfaces));
    let mut names = model_materials(&new.world, gibs);
    names.extend(faces.map(|s| s.material.clone()));
    names.extend(painted.cloned());
    // As the load does: whatever shows one of these later finds it with its strength.
    names.extend(new.world.reflections.keys().cloned());
    let missing = names.into_iter();
    let missing = missing.filter(|name| !input.known.contains(name));
    missing
        .map(|name| {
            let loaded = runtime_materials::load(&input.vfs, &name, input.quality);
            (name, loaded)
        })
        .collect()
}

/// Decodes the sounds of the new entities that the map does not have yet.
fn load_audio(input: &Input, world: &World) -> PreparedLateAudio {
    let mut cues = preparation::world_cues(world);
    let breaks = world.entities.iter();
    let breaks = breaks.filter_map(source_assets::models::brush_break_sound);
    cues.extend(breaks.map(str::to_owned));
    let ladder = |e: &modkit_core::Entity| e.class() == "func_useableladder";
    if world.entities.iter().any(ladder) {
        cues.extend(input.ladder_cues.iter().cloned());
    }
    crate::audio::late::prepare_npc_audio(&input.vfs, &input.audio, &input.waves, &cues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_triangles_move_when_their_layer_changes() {
        use crate::world_swap::triangles::tests::faces;
        use bevy::{math::Vec3, shape::Aabb3d};

        let layer = |order, size| DecalLayer {
            bounds: Aabb3d::from_min_max(Vec3::ZERO, Vec3::splat(size)),
            order,
        };
        let mark = || faces("paper", Some(0), &[0.]);
        let version = |placement| {
            let mut world = World::default();
            let mut layered = Vec::new();
            if let Some(draw) = placement {
                layered.push((mark(), draw));
            } else {
                world.surfaces.push(mark());
            }
            Version {
                world,
                layered,
                entities: Vec::new(),
                removed_props: BTreeSet::new(),
            }
        };
        let original = Some(layer(1, 16.));
        for (before, after) in [
            (None, original),
            (original, None),
            (original, Some(layer(2, 16.))),
            (original, Some(layer(1, 32.))),
        ] {
            let (mut removed, added) = new_faces(&version(before), &mut version(after));
            assert_eq!(added.len(), 1);
            assert_eq!(added[0].layer, after);
            assert!(removed.take_layer(&mark(), after).is_none());
            assert!(
                removed
                    .take_layer(&mark(), before)
                    .unwrap()
                    .indices
                    .is_empty()
            );
        }
        let (removed, added) = new_faces(&version(original), &mut version(original));
        assert_eq!(removed.count(), 0);
        assert!(added.is_empty());
    }

    /// An extension that counts how often it is asked for its edits, and told that they stay.
    #[derive(Default)]
    struct Counted {
        fingerprint: Option<u64>,
        asked: std::sync::atomic::AtomicUsize,
        told: std::sync::atomic::AtomicUsize,
    }

    impl WorldExtension for Counted {
        fn id(&self) -> &str {
            "counted"
        }
        fn extend(
            &self,
            _: &str,
            _: &str,
            _: &mut World,
            _: &dyn modkit_core::world_extension::ModelShapes,
        ) -> usize {
            self.asked
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        }
        fn fingerprint(&self, _: &str, _: &str) -> Option<u64> {
            self.fingerprint
        }
        fn stays(&self, game: &str, map: &str) {
            assert_eq!((game, map), ("game", "map"));
            self.told.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// The map file is not there, so only a swap that needs no version built gets through.
    #[test]
    fn an_extension_whose_edits_stay_is_told_and_not_asked() {
        let build = |then: Option<u64>, now: Option<u64>| {
            let counted = |fingerprint| Counted {
                fingerprint,
                ..Default::default()
            };
            let now = Arc::new(counted(now));
            let kept = Kept {
                key: Key(false, vec![7]),
                base: Base::of(&World::default()),
                version: Version {
                    world: World::default(),
                    layered: Vec::new(),
                    entities: Vec::new(),
                    removed_props: BTreeSet::new(),
                },
                lighting: None,
            };
            let input = Input {
                vfs: Default::default(),
                name: ("game".into(), "map".into()),
                versions: [vec![Arc::new(counted(then))], vec![now.clone()]],
                pages: None,
                live_pages: 0,
                entities: None,
                overlays: Vec::new(),
                lost: BTreeSet::new(),
                root_lod: 0,
                quality: (0, false, true),
                sun: false,
                known: BTreeSet::new(),
                npcs: BTreeSet::new(),
                waters: Default::default(),
                waves: BTreeSet::new(),
                audio: Default::default(),
                ladder_cues: BTreeSet::new(),
                kept: Some(Arc::new(kept)),
            };
            let built = Versions::build(&input, &Cancellation::default());
            let counts =
                [&now.asked, &now.told].map(|n| n.load(std::sync::atomic::Ordering::Relaxed));
            (built.map(|versions| versions.bsp.is_none()).ok(), counts)
        };
        assert_eq!(build(Some(7), Some(7)), (Some(true), [0, 1]));
        for (then, now) in [(7, 8), (8, 8), (8, 7)] {
            assert_eq!(build(Some(then), Some(now)), (None, [0, 0]));
        }
        assert_eq!(build(None, None), (None, [0, 0]), "it does not tell");
    }

    #[test]
    fn an_entity_of_the_map_goes_as_an_info_null_and_comes_back() {
        let world = |classes: &[&str]| {
            let entity = |class: &&str| Entity {
                properties: vec![("classname".into(), (*class).into())],
            };
            World {
                entities: classes.iter().map(entity).collect(),
                ..World::default()
            }
        };
        let (whole, without) = (world(&["a", "func_door"]), world(&["a", "info_null"]));
        let own = |emptied: &[usize], returning: &[usize]| OwnChanges {
            emptied: emptied.into(),
            returning: returning.into(),
            ..OwnChanges::default()
        };
        assert_eq!(check_base(&whole, &without).unwrap(), own(&[1], &[]));
        assert_eq!(check_base(&without, &without).unwrap(), own(&[], &[]));
        assert_eq!(check_base(&without, &whole).unwrap(), own(&[], &[1]));
        assert!(check_base(&whole, &world(&["a", "func_brush"])).is_err());
        assert!(own_entity(&whole, 1).is_err(), "without a model");
        let prop = World {
            entities: vec![Entity {
                properties: vec![
                    ("classname".into(), "prop_dynamic".into()),
                    ("model".into(), "models/props_c17/lamp.mdl".into()),
                ],
            }],
            ..World::default()
        };
        assert!(own_entity(&prop, 0).is_ok(), "returning prop_dynamic");
    }

    #[test]
    fn a_brush_entity_of_the_map_may_change_its_materials_but_not_its_shape() {
        let world = |material: &str, page: Option<usize>| World {
            brush_models: vec![BrushModel {
                id: 7,
                surfaces: vec![Surface {
                    background: false,
                    material: material.into(),
                    vertices: Vec::new(),
                    indices: Vec::new(),
                    lightmap: page,
                    flex_source: None,
                }],
                brushes: Vec::new(),
                mins: glam::Vec3::ZERO,
                maxs: glam::Vec3::ONE,
            }],
            ..World::default()
        };
        let old = world("a/wood", None);
        let same = check_base(&old, &world("a/wood", None)).unwrap();
        assert_eq!(same, OwnChanges::default());
        let other = check_base(&old, &world("a/metal", None)).unwrap();
        assert_eq!(other.repainted, [(7, vec!["a/metal".to_owned()])].into());
        assert!(check_base(&old, &world("a/metal", Some(1))).is_err());
        let shown = |material: &str, properties: &[(&str, &str)]| World {
            entities: vec![Entity {
                properties: (properties.iter())
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            }],
            ..world(material, None)
        };
        let brush = [("classname", "func_brush"), ("model", "*7")];
        let paint = |own: &[(&str, &str)], sky: &[usize]| {
            let mut new = shown("a/metal", own);
            new.background_entities = sky.into();
            check_base(&shown("a/wood", own), &new).is_ok()
        };
        assert!(
            paint(&brush, &[]) && !paint(&brush, &[0]),
            "in the 3D skybox"
        );
        assert!(!paint(&[brush[0], brush[1], ("renderfx", "3")], &[]));
    }

    /// A load leaves the children of a door it lacks; the running map would take them along.
    #[test]
    fn a_door_of_the_map_with_something_on_it_needs_a_load() {
        let world = |class: &str, parent: &str| {
            let entity = |pairs: [(&str, &str); 2]| Entity {
                properties: pairs.map(|(k, v)| (k.into(), v.into())).into(),
            };
            let door = [("classname", class), ("targetname", "Gate")];
            let lamp = [("classname", "light"), ("parentname", parent)];
            World {
                entities: vec![entity(door), entity(lamp)],
                ..World::default()
            }
        };
        for (parent, live) in [("gate", false), ("other", true)] {
            let worlds = ["func_door", "info_null"].map(|class| world(class, parent));
            assert_eq!(check_base(&worlds[0], &worlds[1]).is_ok(), live);
            assert_eq!(check_base(&worlds[1], &worlds[0]).is_ok(), live);
        }
    }

    #[test]
    fn only_a_decal_applied_at_map_load_may_move_among_the_maps_own_entities() {
        let world = |pairs: &[(&str, &str)], at: &str| {
            let pairs = pairs.iter().copied().chain([("origin", at)]);
            let entity = Entity {
                properties: pairs.map(|(k, v)| (k.to_owned(), v.to_owned())).collect(),
            };
            World {
                entities: vec![entity],
                ..World::default()
            }
        };
        let moves = |pairs: &[(&str, &str)]| {
            check_base(&world(pairs, "0 0 0"), &world(pairs, "6 0 0")).is_ok()
        };
        assert!(moves(&[("classname", "infodecal")]));
        assert!(!moves(&[("classname", "infodecal"), ("targetname", "a")]));
        assert!(!moves(&[("classname", "info_target")]));
        assert!(moves(&[("classname", "light_spot")]));
        assert!(!moves(&[("classname", "light"), ("targetname", "a")]));
    }

    #[test]
    fn only_the_static_props_whose_look_differs_are_drawn_anew() {
        let world = |looks: [&str; 3]| World {
            model_instances: looks
                .map(|look| ModelInstance {
                    look: look.into(),
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        let old = world(["", "?glow=1", "?gloss=1"]);
        let new = world(["", "?glow=1", ""]);
        assert_eq!(relooked(&old, &new), [2].into());
    }

    #[test]
    fn a_static_prop_is_drawn_anew_when_the_samples_that_light_it_differ() {
        use modkit_core::lighting::{AmbientSample, LightLeaf, LightingData};
        let world = |light: f32, tint: Option<[f32; 3]>| World {
            model_instances: vec![ModelInstance::default()],
            light_tint: tint,
            lighting: Some(Arc::new(LightingData {
                root: -1,
                leaves: vec![LightLeaf {
                    contents: 0,
                    flags: 0,
                    mins: glam::Vec3::NEG_ONE,
                    maxs: glam::Vec3::ONE,
                    ambient_count: 1,
                    ambient_first: 0,
                    sky_faces: Vec::new(),
                    brushes: Vec::new(),
                }],
                ambient: vec![AmbientSample {
                    cube: [glam::Vec3::splat(light); 6],
                    position: [128; 3],
                }],
                ..Default::default()
            })),
            ..Default::default()
        };
        let night = Some([0.1; 3]);
        let moved = |mut world: World| {
            let lighting = Arc::make_mut(world.lighting.as_mut().unwrap());
            lighting.lights.push(modkit_core::lighting::WorldLight {
                origin: glam::Vec3::ZERO,
                intensity: glam::Vec3::ONE,
                normal: glam::Vec3::NEG_Z,
                kind: modkit_core::lighting::EmitType::Sky,
                style: 0,
                stopdot: 0.,
                stopdot2: 0.,
                exponent: 0.,
                radius: 0.,
                attenuation: [0.; 3],
                flags: 0,
            });
            world
        };
        let count = |old: &World, new: &World| relooked(old, new).len();
        assert_eq!(count(&world(1., night), &world(2., night)), 1);
        assert_eq!(count(&world(1., night), &world(1.05, night)), 0);
        assert_eq!(count(&world(1., None), &world(2., None)), 0);
        assert_eq!(count(&world(1., None), &world(1., night)), 1);
        assert_eq!(count(&world(1., night), &moved(world(1., night))), 1);
        assert_eq!(count(&world(1., None), &moved(world(1., None))), 0);
    }
}
