//! One version of the map, as its extensions make it, and the one that is kept: the running map's,
//! so that the next swap builds only the other, or none when that is the same.
use super::build::{Extensions, Input};
use super::entities::{Added, npc_kind};
use crate::assets::{DecalLayer, loading::extend_world};
use anyhow::{Result, bail};
use modkit_core::{BrushModel, Surface, World, lighting::LightingData};
use source_assets::bsp::Bsp;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The map's own counts, before any extension.
#[derive(Clone, Copy)]
pub(super) struct Base {
    pub(super) entities: usize,
    pub(super) models: usize,
    pub(super) pages: usize,
}

impl Base {
    pub(super) fn of(world: &World) -> Self {
        Self {
            entities: world.entities.len(),
            models: world.brush_models.len(),
            pages: world.lightmaps.len(),
        }
    }
}

/// One version of the map, with what the extensions added taken apart.
#[derive(Clone)]
pub(super) struct Version {
    pub(super) world: World,
    pub(super) layered: Vec<(Surface, DecalLayer)>,
    pub(super) entities: Vec<Added>,
    pub(super) removed_props: BTreeSet<usize>,
}

impl Version {
    pub(super) fn new(
        mut world: World,
        input: &Input,
        extensions: &Extensions,
        base: &Base,
    ) -> Result<Self> {
        let (game, map) = (&input.name.0, &input.name.1);
        let mut errors = Vec::new();
        let extensions = (&extensions[..], game.as_str(), map.as_str());
        let layered = extend_world(&mut world, &input.vfs, extensions, &mut errors);
        let short = world.entities.len() < base.entities
            || world.brush_models.len() < base.models
            || world.lightmaps.len() < base.pages;
        if short {
            bail!("an extension took out entities, brush models or lightmaps of the map");
        }
        let mut models: BTreeMap<usize, BrushModel> = world
            .brush_models
            .split_off(base.models)
            .into_iter()
            .map(|model| (model.id, model))
            .collect();
        // Wound back: `Gameplay::insert_brush_entity` takes a model as decoded.
        crate::assets::render_winding(models.values_mut().flat_map(|m| &mut m.surfaces));
        let entities = world.entities.split_off(base.entities);
        let mut sky = std::mem::take(&mut world.background_entities);
        let added: BTreeSet<usize> = sky
            .iter()
            .copied()
            .filter(|&i| i >= base.entities)
            .collect();
        sky.retain(|i| !added.contains(i));
        world.background_entities = sky;
        let entities = entities.into_iter().enumerate().map(|(i, entity)| {
            let model = entity.get("model").and_then(|m| m.strip_prefix('*'));
            let model = model.and_then(|id| id.parse::<usize>().ok());
            Added {
                ambient: world.model_ambient.remove(&(base.entities + i)),
                brush: model.and_then(|id| models.remove(&id)),
                instance: None,
                background: added.contains(&(base.entities + i)),
                entity,
            }
        });
        Ok(Self {
            entities: entities.collect(),
            removed_props: std::mem::take(&mut world.removed_static_props),
            world,
            layered,
        })
    }

    /// Gives every face its live lightmap page.
    pub(super) fn renumber(&mut self, pages: &dyn Fn(usize) -> usize) {
        let models = self.entities.iter_mut().filter_map(|e| e.brush.as_mut());
        let faces = self.world.surfaces.iter_mut();
        let faces = faces.chain(&mut self.world.overlays);
        let faces = faces.chain(self.layered.iter_mut().map(|(surface, _)| surface));
        for surface in faces.chain(models.flat_map(|m| &mut m.surfaces)) {
            surface.lightmap = surface.lightmap.map(pages);
        }
        for face in &mut self.world.lightmap_styles {
            face.page = pages(face.page);
        }
    }

    /// Reads the models of the entities `fresh` and of the static props only this version has
    /// (`other` lacks them, or shows them `relooked`), and merges those props into the faces, as
    /// the load does for all.
    pub(super) fn read_models(
        &mut self,
        input: &Input,
        bsp: Option<&Bsp>,
        (other, relooked, fresh): (&BTreeSet<usize>, &BTreeSet<usize>, &[usize]),
        returning: &mut [(usize, Added)],
    ) {
        let world = &mut self.world;
        let props = 0..world.model_instances.len();
        let shown = |i: &usize| {
            (other.contains(i) || relooked.contains(i)) && !self.removed_props.contains(i)
        };
        world.removed_static_props = props.filter(|i| !shown(i)).collect();
        let returning_models: Vec<usize> = returning
            .iter()
            .enumerate()
            // An NPC's comes with its template.
            .filter(|(_, (_, added))| added.brush.is_none() && npc_kind(&added.entity).is_none())
            .map(|(i, _)| i)
            .collect();
        let fresh_sky = fresh
            .iter()
            .enumerate()
            .filter(|(_, i)| self.entities[**i].background)
            .map(|(n, _)| n);
        let back_sky = returning_models
            .iter()
            .enumerate()
            .filter(|(_, i)| returning[**i].1.background)
            .map(|(n, _)| fresh.len() + n);
        world.background_entities = fresh_sky.chain(back_sky).collect();
        world.entities = fresh
            .iter()
            .map(|&i| self.entities[i].entity.clone())
            .chain(
                returning_models
                    .iter()
                    .map(|&i| returning[i].1.entity.clone()),
            )
            .collect();
        source_assets::models::append_map_models(world, &input.vfs, input.root_lod, bsp);
        crate::assets::envmap_select::place_probes(world);
        // What extensions add to rigs, for models that only the swap brings.
        if !fresh.is_empty() || !returning_models.is_empty() {
            let extensions = &input.versions[1];
            modkit_core::world_extension::rig_world_extensions(extensions, world, &*input.vfs);
        }
        for instance in &world.model_instances {
            if let Some(entity) = instance.entity {
                if let Some(&slot) = fresh.get(entity) {
                    self.entities[slot].instance = Some(instance.clone());
                } else if let Some(&slot) = returning_models.get(entity - fresh.len()) {
                    returning[slot].1.instance = Some(instance.clone());
                }
            }
        }
        world.model_instances.retain(|i| i.entity.is_none());
    }
}

/// What stands for all that goes into a version: what each extension would make of the map, by
/// its own word, and whether the light is the HDR one.
#[derive(Clone, PartialEq)]
pub(super) struct Key(pub(super) bool, pub(super) Vec<u64>);

impl Key {
    /// `None` when an extension does not tell.
    pub(super) fn of(extensions: &Extensions, input: &Input) -> Option<Self> {
        let (game, map) = (&input.name.0, &input.name.1);
        let told = extensions.iter().map(|e| e.fingerprint(game, map));
        Some(Self(input.quality.1, told.collect::<Option<_>>()?))
    }
}

/// The version on the running map, as `Version::new` left it. Its lightmap pages are the running
/// map's own (`share_pages`), so it holds little besides the faces.
pub(crate) struct Kept {
    pub(super) key: Key,
    pub(super) base: Base,
    pub(super) version: Version,
    /// The map's own light: versions that do not touch it share it, which tells them alike.
    pub(super) lighting: Option<Arc<LightingData>>,
}

impl Kept {
    /// Gives the live map this version's pages in place of its equal ones, so that they are held
    /// once. `pages`: the live numbers of those the extensions added.
    pub(super) fn share_pages(&self, live: &mut World, pages: &[usize]) {
        let places = (0..self.base.pages).chain(pages.iter().copied());
        for (page, place) in self.version.world.lightmaps.iter().zip(places) {
            live.lightmaps[place] = page.clone();
        }
    }
}
