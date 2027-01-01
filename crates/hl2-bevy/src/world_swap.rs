//! Makes the running map what its extensions would make of it now, without a load
//! (`Gameplay::swap_world`): a worker builds the map as they left it and as they would now
//! (`build`), and the difference goes in at once when every asset it needs is here
//! (`Gameplay::install_swap`). Frames without a swap do nothing.

mod build;
mod entities;
mod outdoors;
mod ropes;
mod triangles;
mod version;
mod waters;

pub(crate) use build::{NewFaces, Prepared};
pub(crate) use entities::{Added, NpcKind, npc_kind};
pub(crate) use triangles::append;

use crate::assets::{envmap_select::Reflection, work::Work};
use crate::audio::{Audio, preparation::ladder_cues, reuse::AudioReuse};
use crate::effects::Effects;
use crate::gameplay::{
    Gameplay, Swapped,
    world_swap::{Extended, Request},
};
use crate::rendering::world_cells::{Source, WorldSources};
use crate::rendering::{LightmapPages, ModelCache, SourceMaterial, WorldMaterials};
use crate::simulation::Simulation;
use crate::ui_host::Console;
use bevy::ecs::system::SystemParam;
use bevy::prelude::{Assets, Image, Mesh, Res, ResMut, Resource};
use modkit_core::World;
use source_assets::vpk::Vfs;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

pub(crate) fn unchanged(a: &World, b: &World, brush: usize) -> bool {
    build::unchanged(a, b, brush)
}

/// The map's content, what its extensions made, and the swap being prepared.
#[derive(Resource)]
pub(crate) struct WorldSwaps {
    vfs: Arc<Vfs>,
    audio: Arc<AudioReuse>,
    game: String,
    extended: Extended,
    job: Option<(Instant, Work<Prepared>)>,
    /// A prepared swap held until its NPCs' classes have loaded.
    waiting: Option<Waiting>,
    /// What the last swap made of the map, for the next. Nothing before the first one.
    kept: Option<Arc<version::Kept>>,
}

struct Waiting {
    new: Prepared,
    tickets: Vec<Arc<()>>,
    worker_ms: f64,
}

impl WorldSwaps {
    pub(crate) fn new(loaded: &crate::assets::LoadedMap, audio: Arc<AudioReuse>) -> Self {
        Self {
            vfs: loaded.vfs.clone(),
            audio,
            game: loaded.game.clone(),
            extended: Extended::at_load(loaded),
            job: None,
            waiting: None,
            kept: None,
        }
    }
}

/// What the worker reads and the install changes.
#[derive(SystemParam)]
pub(crate) struct Host<'w> {
    game: ResMut<'w, Gameplay>,
    sim: ResMut<'w, Simulation>,
    console: Res<'w, Console>,
    options: Option<Res<'w, crate::Options>>,
    caps: Option<Res<'w, crate::TextureCaps>>,
    audio: Option<ResMut<'w, Audio>>,
}

#[derive(SystemParam)]
pub(crate) struct Drawing<'w, 's> {
    cache: Option<ResMut<'w, ModelCache>>,
    textures: Option<ResMut<'w, WorldMaterials>>,
    pages: Option<ResMut<'w, LightmapPages>>,
    sources: Option<ResMut<'w, WorldSources>>,
    effects: ResMut<'w, Effects>,
    images: ResMut<'w, Assets<Image>>,
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<SourceMaterial>>,
    detail_materials: ResMut<'w, Assets<crate::rendering::detail_props::DetailMaterial>>,
    outdoors: outdoors::Drawn<'w, 's>,
    strung: ropes::Strung<'w, 's>,
    waters: waters::Drawn<'w, 's>,
}

/// Starts the swap asked for and installs the one that is ready.
pub(crate) fn poll(mut swaps: ResMut<WorldSwaps>, mut host: Host, mut drawing: Drawing) {
    if let Some((started, job)) = &swaps.job {
        let started = *started;
        let Some(result) = job.poll() else {
            return;
        };
        swaps.job = None;
        let worker_ms = started.elapsed().as_secs_f64() * 1000.;
        match result {
            Ok(new) => {
                let added: Vec<_> = new.entities.iter().zip(&new.lineup.kept).collect();
                let added = added.into_iter().filter(|(_, kept)| kept.is_none());
                let added: Vec<_> = added.map(|(a, _)| &a.entity).collect();
                let back: Vec<_> = new.returning.iter().map(|(_, a)| &a.entity).collect();
                swaps.waiting = Some(Waiting {
                    tickets: host.game.want_npc_templates(&added, &back),
                    new,
                    worker_ms,
                });
            }
            Err(error) => host.game.exchange.outcome = Some(Err(error)),
        }
    }
    let loading = |w: &Waiting| w.tickets.iter().any(|t| Arc::strong_count(t) > 1);
    if swaps.waiting.as_ref().is_some_and(loading) {
        return;
    }
    if let Some(Waiting {
        mut new, worker_ms, ..
    }) = swaps.waiting.take()
    {
        let installing = Instant::now();
        let kept = new.kept.take();
        let outcome = install(new, &mut swaps.extended, &mut host, &mut drawing);
        swaps.kept = kept.filter(|_| outcome.is_ok());
        if let (Some(kept), Ok(swapped)) = (&swaps.kept, &outcome) {
            kept.share_pages(Arc::make_mut(&mut host.game.world), &swapped.pages);
        }
        let outcome = outcome.map(|swapped| Swapped {
            worker_ms,
            install_ms: installing.elapsed().as_secs_f64() * 1000.,
            ..swapped
        });
        host.game.exchange.outcome = Some(outcome);
    }
    if host.game.exchange.request.is_none() {
        return;
    }
    let request = host.game.exchange.request.take().expect("checked above");
    match start(&swaps, request, &host, &drawing) {
        Ok(job) => swaps.job = Some((Instant::now(), job)),
        Err(error) => host.game.exchange.outcome = Some(Err(error)),
    }
}

fn start(
    swaps: &WorldSwaps,
    Request { before, restore }: Request,
    host: &Host,
    drawing: &Drawing,
) -> Result<Work<Prepared>, String> {
    let options = host.options.as_deref().ok_or("no map extensions here")?;
    let cache = drawing.cache.as_deref().ok_or("the map is not drawn yet")?;
    let now = options.world_extensions.clone();
    if !now.iter().any(|e| e.id() == before.id()) {
        return Err(format!(
            "{} is not one of the game's extensions",
            before.id()
        ));
    }
    let then = now.iter().map(|e| match e.id() == before.id() {
        true => before.clone(),
        false => e.clone(),
    });
    let video = &host.console.source.config.video;
    let compressed = host.caps.as_deref().is_some_and(|c| c.bc);
    let input = build::Input {
        vfs: swaps.vfs.clone(),
        name: (swaps.game.clone(), host.game.world.name.clone()),
        versions: [then.collect(), now.clone()],
        pages: swaps.extended.pages.clone(),
        live_pages: host.game.world.lightmaps.len(),
        overlays: host.game.world.overlays.clone(),
        entities: swaps.extended.entities.clone(),
        lost: match restore {
            true => host.game.scene.killed().collect(),
            false => Default::default(),
        },
        npcs: host.game.npc_kinds(),
        waters: drawing.waters.gone(&host.game),
        root_lod: video.root_lod(),
        sun: drawing.effects.sun_depth.is_ready() && host.game.impacts.finds_sky(&host.game.world),
        quality: (video.picmip(), video.hdr.is_hdr(), compressed),
        known: cache.definitions.keys().cloned().collect(),
        waves: host
            .audio
            .as_deref()
            .map(Audio::loaded_wave_paths)
            .unwrap_or_default(),
        audio: swaps.audio.clone(),
        ladder_cues: ladder_cues(&host.game),
        kept: swaps.kept.clone(),
    };
    Work::spawn("hl2-world-swap", move |cancel| {
        build::prepare(&input, &cancel)
    })
}

/// Puts a prepared swap in with its materials, gibs and sounds, or refuses it whole.
fn install(
    mut new: Prepared,
    extended: &mut Extended,
    host: &mut Host,
    drawing: &mut Drawing,
) -> Result<Swapped, String> {
    let Drawing {
        cache: Some(cache),
        textures: Some(textures),
        pages: Some(pages),
        sources: Some(sources),
        effects,
        images,
        meshes,
        materials,
        detail_materials,
        outdoors,
        strung,
        waters,
    } = drawing
    else {
        return Err("the map is not drawn yet".into());
    };
    let game = &mut *host.game;
    let loaded = std::mem::take(&mut new.materials);
    cache.reflections = new.world.reflections.clone();
    let caches = (&mut **cache, &mut **textures);
    crate::runtime_materials::install(loaded, caches, images, (game, effects));
    let gibs = std::mem::take(&mut new.gibs);
    effects.add_models(gibs, cache, meshes, materials);
    if let Some(audio) = host.audio.as_deref_mut() {
        audio.merge_late(std::mem::take(&mut new.audio), &mut game.scene.lipsync);
    }
    let first_page = game.world.lightmaps.len();
    let light_tint = new.world.light_tint;
    let lights_changed = new.world.lighting.as_ref().map(|l| &l.lights)
        != game.world.lighting.as_ref().map(|l| &l.lights);
    let base_lighting = (!new.base_pages_changed.is_empty()
        || light_tint != game.world.light_tint
        || lights_changed)
        .then(|| (new.world.lighting.clone(), new.world.model_ambient.clone()));
    let (gone, before) = (waters.gone(game), game.world.entities.len());
    let (mut swapped, follow) = game.install_swap(&mut new, extended, &mut host.sim.physics)?;
    if let Some(audio) = host.audio.as_deref_mut() {
        audio.adopt_ambient(&game.world);
    }
    waters.give_back(&gone, &game.world, before);
    apply_light_tint(
        cache,
        std::sync::Arc::make_mut(&mut game.world),
        materials,
        detail_materials,
        light_tint,
    );
    let retuned = retune(cache, &new.retuned);
    swapped.reflections = retuned.len();
    game.follow_reflections(retuned);
    let assets = (&mut **images, &mut **meshes, &mut **materials);
    swapped.outdoors = std::mem::take(&mut new.outdoors).install(game, effects, outdoors, assets);
    match new.ropes.take() {
        Some(ropes::Change::Strung(ropes)) => {
            let states = &game.scene.states;
            let poses = states.iter().map(|s| (s.origin, s.rotation)).collect();
            let sampling = host.console.source.config.video.texture_sampling();
            strung.replace(ropes, poses, sampling);
        }
        Some(ropes::Change::Relit(lights)) => strung.relight(&lights, meshes),
        None => {}
    }
    pages.append(&game.world.lightmaps[first_page..], images);
    if let Some((lighting, model_ambient)) = base_lighting {
        let world = std::sync::Arc::make_mut(&mut game.world);
        for (index, page) in new.base_pages_changed.drain(..) {
            if let Some(slot) = world.lightmaps.get_mut(index) {
                *slot = page.clone();
                pages.replace(index, &page, images);
            }
        }
        world.lighting = lighting;
        for (id, ambient) in model_ambient {
            if let Some(slot) = world.model_ambient.get_mut(&id) {
                *slot = ambient;
            }
        }
    }
    pages.forget(&follow.unused_pages);
    for (index, layer) in follow.layers {
        let surface = &game.world.surfaces[index];
        let definition = &cache.definitions[&surface.material];
        let source = Source::Surface(index as u32);
        sources.adopt(source, surface, definition, (None, Some(layer)));
    }
    Ok(swapped)
}

/// Updates `world.light_tint`, `cache.light_tint`, cubemap reflection tints, and detail-prop
/// grass tint when a live swap changes the style's light tint.
fn apply_light_tint(
    cache: &mut ModelCache,
    world: &mut World,
    materials: &mut Assets<SourceMaterial>,
    detail_materials: &mut Assets<crate::rendering::detail_props::DetailMaterial>,
    next: Option<[f32; 3]>,
) {
    let old = crate::rendering::envmap_scale(cache.light_tint);
    let new = crate::rendering::envmap_scale(next);
    cache.light_tint = next;
    world.light_tint = next;
    if old != new {
        let ratio = std::array::from_fn::<f32, 3, _>(|i| new[i] / old[i]);
        for (_, material) in materials.iter_mut() {
            material.envmap_tint.x *= ratio[0];
            material.envmap_tint.y *= ratio[1];
            material.envmap_tint.z *= ratio[2];
        }
    }
    let detail_rgb = next.unwrap_or([1.; 3]);
    let tint = bevy::math::Vec4::new(detail_rgb[0], detail_rgb[1], detail_rgb[2], 1.);
    for (_, material) in detail_materials.iter_mut() {
        if material.tint != tint {
            material.tint = tint;
        }
    }
}

/// Gives the materials in play their new reflection, whatever the case of their names; tells
/// which began or stopped reflecting the nearest cubemap sample.
fn retune(
    cache: &mut ModelCache,
    retuned: &BTreeMap<String, Reflection>,
) -> BTreeMap<String, bool> {
    if retuned.is_empty() {
        return BTreeMap::new();
    }
    let shown = cache.definitions.iter();
    let changed = shown.filter_map(|(name, material)| {
        let new = *retuned.get(&name.to_ascii_lowercase())?;
        (new != Reflection::of(material)).then(|| (name.clone(), new))
    });
    let changed: Vec<_> = changed.collect();
    let toggled = changed.into_iter().filter_map(|(name, reflection)| {
        let mut material = cache.definitions.remove(&name)?;
        let before = cache.reflects(&material);
        reflection.apply(&mut material);
        let toggled = before != cache.reflects(&material);
        cache.definitions.insert(name.clone(), material);
        Some((name, toggled))
    });
    toggled.collect()
}

#[cfg(test)]
mod owned_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{MaterialData, envmap_select::set_strength};

    /// A weapon that first shows while a swap is prepared comes in with the strength of before.
    #[test]
    fn a_material_that_came_in_during_the_bake_follows_its_new_strength() {
        let mut cache = ModelCache {
            reflections: [("models/items/tin".to_owned(), 0.)].into(),
            ..Default::default()
        };
        for name in ["models/Items/Tin", "models/Items/Can"] {
            cache.define(name.into(), MaterialData::default());
        }
        let mut glossy = MaterialData::default();
        set_strength(&mut glossy, 2.);
        let new = [("models/items/tin".to_owned(), Reflection::of(&glossy))].into();
        let told = retune(&mut cache, &new);
        assert_eq!(told, [("models/Items/Tin".to_owned(), true)].into());
        let tin = &cache.definitions["models/Items/Tin"];
        assert_eq!(Reflection::of(tin), Reflection::of(&glossy));
        assert!(
            retune(&mut cache, &new).is_empty(),
            "nothing left to change"
        );
    }

    #[test]
    fn apply_light_tint_scales_reflections_and_detail_props_across_round_trip() {
        let mut cache = ModelCache::default();
        let mut world = World::default();
        let mut materials = Assets::<SourceMaterial>::default();
        let mut detail_materials =
            Assets::<crate::rendering::detail_props::DetailMaterial>::default();
        let mat_handle = materials.add(SourceMaterial {
            envmap_tint: bevy::math::Vec4::new(0.8, 0.6, 0.4, 1.0),
            ..Default::default()
        });
        let detail_handle =
            detail_materials.add(crate::rendering::detail_props::DetailMaterial::for_test());

        let night = [0.25, 0.5, 0.75];
        apply_light_tint(
            &mut cache,
            &mut world,
            &mut materials,
            &mut detail_materials,
            Some(night),
        );
        assert_eq!(cache.light_tint, Some(night));
        assert_eq!(world.light_tint, Some(night));
        let tinted = materials.get(&mat_handle).unwrap().envmap_tint;
        assert!((tinted.x - 0.2).abs() < 1e-5);
        assert!((tinted.y - 0.3).abs() < 1e-5);
        assert!((tinted.z - 0.3).abs() < 1e-5);
        assert_eq!(tinted.w, 1.0);
        assert_eq!(
            detail_materials.get(&detail_handle).unwrap().tint,
            bevy::math::Vec4::new(0.25, 0.5, 0.75, 1.0)
        );

        // Zero brightness followed by daylight restores the original envmap_tint.
        apply_light_tint(
            &mut cache,
            &mut world,
            &mut materials,
            &mut detail_materials,
            Some([0., 0., 0.]),
        );
        assert_eq!(
            detail_materials.get(&detail_handle).unwrap().tint,
            bevy::math::Vec4::new(0., 0., 0., 1.)
        );
        apply_light_tint(
            &mut cache,
            &mut world,
            &mut materials,
            &mut detail_materials,
            None,
        );
        assert_eq!(cache.light_tint, None);
        assert_eq!(world.light_tint, None);
        let restored = materials.get(&mat_handle).unwrap().envmap_tint;
        assert!((restored.x - 0.8).abs() < 1e-3, "{restored:?}");
        assert!((restored.y - 0.6).abs() < 1e-3, "{restored:?}");
        assert!((restored.z - 0.4).abs() < 1e-3, "{restored:?}");
        assert_eq!(
            detail_materials.get(&detail_handle).unwrap().tint,
            bevy::math::Vec4::ONE
        );
    }
}
