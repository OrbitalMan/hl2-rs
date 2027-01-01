//! Installed models shown without an entity: nothing in the simulation, the physics, the saves
//! or the map's entity list knows of them. A model is read on a worker thread the first time
//! it is asked for, stands in its first sequence's first pose unless its owner plays another
//! ([`Playing`], `moving`), is lit where it is as any studio model, and only the player's own camera draws it ([`LAYER`]), so monitors, reflections and
//! point views never do.
use crate::{
    assets::MaterialData,
    effects::{self, ModelPart},
    gameplay::Gameplay,
    gpu_skinning::Skeleton,
    rendering::{self, ModelCache, SourceMaterial},
    runtime_props::RuntimeProps,
    ui_host::Console,
};
use bevy::camera::visibility::RenderLayers;
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::{
    App, Assets, Commands, Component, DetectChangesMut, Image, IntoScheduleConfigs, Mesh, Mesh3d,
    MeshMaterial3d, Plugin, PostUpdate, Res, ResMut, Resource, Transform, TransformSystems, Vec3,
    Visibility, resource_exists,
};
use modkit_core::lighting::StyleMark;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

mod moving;
pub use moving::Sequence;
use moving::{Bones, Draws, Joints, Moving, Roots};

/// The render layer of these models; only the player's world camera shows it.
pub(crate) const LAYER: usize = 8;

/// A model, where it stands (Source units) and the colour its textures are multiplied by.
#[derive(Clone, Debug, PartialEq)]
pub struct LooseModel {
    pub model: String,
    pub origin: glam::Vec3,
    pub rotation: glam::Quat,
    /// A gamma value, as the shader takes it; above 1 brightens.
    pub tint: [f32; 3],
    /// The linear tint of `$selfillum`-masked glow areas, instead of the model's own. Either
    /// shows as it is, whatever `tint` is.
    pub glow_tint: Option<[f32; 3]>,
    pub visible: bool,
    /// The sequence it is in; `None` for how it stands otherwise.
    pub playing: Option<Playing>,
    /// Bone names (and their descendants) collapsed to zero scale.
    pub hidden_bones: Vec<String>,
}

/// A moment of one of a model's sequences, by its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Playing {
    pub sequence: String,
    /// Since it began. One that does not loop stays at its end.
    pub seconds: f32,
}

/// The models to show, by a name their owner chooses.
#[derive(Resource, Default)]
pub struct LooseModels {
    wanted: BTreeMap<String, LooseModel>,
    shown: BTreeMap<String, Shown>,
    parts: BTreeMap<String, Parts>,
}

impl LooseModels {
    /// Shows the model `name`, or moves the one that is there.
    pub fn show(&mut self, name: &str, model: LooseModel) {
        match self.wanted.get_mut(name) {
            Some(current) => *current = model,
            None => {
                self.wanted.insert(name.to_owned(), model);
            }
        }
    }
    pub fn remove(&mut self, name: &str) {
        self.wanted.remove(name);
    }
    /// The model of `name` in its own space, once it is read; the same `Arc` while it stays.
    pub fn triangles(&self, name: &str) -> Option<&Triangles> {
        match self.parts.get(&self.wanted.get(name)?.model)? {
            Parts::Ready { triangles, .. } => Some(triangles),
            _ => None,
        }
    }
    /// The model's triangles in its own space, excluding triangles weighted to `hidden_bones`
    /// (and their descendants).
    pub fn triangles_without(&self, name: &str, hidden_bones: &[String]) -> Option<Triangles> {
        let Parts::Ready {
            triangles, moving, ..
        } = self.parts.get(&self.wanted.get(name)?.model)?
        else {
            return None;
        };
        match moving.as_deref() {
            Some(moving) if !hidden_bones.is_empty() => {
                Some(moving.triangles_without(hidden_bones))
            }
            _ => Some(triangles.clone()),
        }
    }
    /// The current animated pose `(position, rotation)` of `attachment` in model space for `name`.
    pub fn attachment_pose(
        &self,
        name: &str,
        attachment: &str,
    ) -> Option<(glam::Vec3, glam::Quat)> {
        let shown = self.shown.get(name)?;
        let bones = shown.bones.as_ref()?;
        let Parts::Ready {
            moving: Some(moving),
            ..
        } = self.parts.get(&shown.model)?
        else {
            return None;
        };
        moving.attachment_pose(bones, attachment)
    }
    /// The sequences the model of `name` can play by itself, in its own order, once it is read.
    pub fn sequences(&self, name: &str) -> Option<&[Sequence]> {
        match self.parts.get(&self.wanted.get(name)?.model)? {
            Parts::Ready { moving, .. } => {
                Some(moving.as_ref().map_or(&[], |moving| &moving.sequences))
            }
            _ => None,
        }
    }
    fn idle(&self) -> bool {
        self.wanted.is_empty() && self.shown.is_empty() && self.parts.is_empty()
    }
}

/// The corners of a model's triangles, in Source units.
pub type Triangles = Arc<[[glam::Vec3; 3]]>;

struct Shown {
    model: String,
    draws: Draws,
    /// Original `$selfillumtint` per draw material, so `glow_tint: None` restores it.
    base_self_illum: Vec<Vec3>,
    /// Of a model in a sequence.
    bones: Option<Bones>,
    /// Where it was lit last, and by which lamps.
    lit: Option<(glam::Vec3, StyleMark)>,
    tint: [f32; 3],
    glow_tint: Option<[f32; 3]>,
}

type Slot = Arc<Mutex<Option<Result<Loaded, String>>>>;

enum Parts {
    Loading(Slot),
    Ready {
        still: Vec<ModelPart>,
        triangles: Triangles,
        moving: Option<Box<Moving>>,
    },
    Failed,
}

struct Loaded {
    images: Vec<(String, Image)>,
    definitions: BTreeMap<String, MaterialData>,
    meshes: Vec<(String, Mesh)>,
    triangles: Triangles,
    moving: Option<Box<Moving>>,
}

pub(crate) struct LooseModelsPlugin;
impl Plugin for LooseModelsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LooseModels>().add_systems(
            PostUpdate,
            present
                .run_if(|models: Res<LooseModels>| !models.idle())
                .run_if(resource_exists::<Gameplay>)
                .run_if(resource_exists::<ModelCache>)
                .run_if(resource_exists::<RuntimeProps>)
                .before(TransformSystems::Propagate),
        );
    }
}

type MapContent<'w> = (
    Res<'w, Gameplay>,
    Res<'w, Console>,
    Option<Res<'w, crate::TextureCaps>>,
    ResMut<'w, RuntimeProps>,
    ResMut<'w, ModelCache>,
);
type RenderAssets<'w> = (
    ResMut<'w, Assets<Mesh>>,
    ResMut<'w, Assets<SourceMaterial>>,
    ResMut<'w, Assets<Image>>,
    ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
);
/// What a mesh and its material on the graphics card are made of.
type MapMaterials<'a> = (
    &'a ModelCache,
    &'a mut Assets<Mesh>,
    &'a mut Assets<SourceMaterial>,
);

impl Shown {
    /// Whether these draws can show `wanted`: the same model and skeleton mode.
    fn fits(&self, wanted: &LooseModel, parts: &BTreeMap<String, Parts>) -> bool {
        self.model == wanted.model && self.bones.is_some() == wanted.moves(parts.get(&self.model))
    }
    fn despawn(&self, commands: &mut Commands) {
        for (entity, _) in &self.draws {
            commands.entity(*entity).try_despawn();
        }
        if let Some(bones) = &self.bones {
            bones.despawn(commands);
        }
    }
}

impl LooseModel {
    /// Whether it needs its GPU skeleton: a known sequence or collapsed bones.
    fn moves(&self, parts: Option<&Parts>) -> bool {
        let Some(Parts::Ready {
            moving: Some(moving),
            ..
        }) = parts
        else {
            return false;
        };
        !self.hidden_bones.is_empty()
            || self
                .playing
                .as_ref()
                .is_some_and(|playing| moving.knows(&playing.sequence))
    }
}

fn present(
    mut commands: Commands,
    mut models: ResMut<LooseModels>,
    (game, console, caps, mut props, mut cache): MapContent,
    (mut meshes, mut materials, mut images, mut binds): RenderAssets,
    (mut draws, mut joints): (Roots, Joints),
) {
    let LooseModels {
        wanted,
        shown,
        parts,
    } = &mut *models;
    shown.retain(|name, shown| {
        let keep = (wanted.get(name)).is_some_and(|w| shown.fits(w, parts));
        if !keep {
            shown.despawn(&mut commands);
        }
        keep
    });
    parts.retain(|model, _| wanted.values().any(|w| w.model == *model));
    let bc = caps.as_deref().is_some_and(|c| c.bc);
    for (name, wanted) in wanted.iter() {
        let transform = rendering::entity_transform(wanted.origin, wanted.rotation);
        if !shown.contains_key(name) {
            let part = parts
                .entry(wanted.model.clone())
                .or_insert_with(|| load(&wanted.model, &console, bc, (&mut props, &cache)));
            install(
                part,
                &wanted.model,
                &mut cache,
                (&mut meshes, &mut materials, &mut images),
            );
            let moves = wanted.moves(Some(part));
            let Parts::Ready { still, moving, .. } = part else {
                continue;
            };
            let moving = moving.as_deref_mut().filter(|_| moves);
            let bones = (moving.as_deref()).map(|m| m.bones(&mut commands, &mut binds, transform));
            let ready = match moving {
                Some(moving) => moving.parts((&cache, &mut meshes, &mut materials)),
                None => still,
            };
            let skeleton = bones.as_ref().map(|bones| &bones.skeleton);
            let draws = spawn(&mut commands, (ready, skeleton), &mut materials, transform);
            let base_self_illum = draws
                .iter()
                .map(|(_, mat)| {
                    materials
                        .get(mat)
                        .map_or(Vec3::ONE, |m| m.self_illum.truncate())
                })
                .collect();
            shown.insert(
                name.clone(),
                Shown {
                    model: wanted.model.clone(),
                    draws,
                    base_self_illum,
                    bones,
                    lit: None,
                    tint: wanted.tint,
                    glow_tint: wanted.glow_tint,
                },
            );
        }
        let shown = shown.get_mut(name).expect("inserted above");
        let queries = (&mut draws, &mut joints);
        advance_shown(
            shown,
            wanted,
            parts,
            queries,
            &game,
            &mut materials,
            transform,
        );
    }
}

/// Advances a shown model's bones and transform, and repaints it when it moved, its tint
/// changed, or the lamps it was lit by changed their styles.
fn advance_shown(
    shown: &mut Shown,
    wanted: &LooseModel,
    parts: &BTreeMap<String, Parts>,
    queries: (&mut Roots<'_, '_>, &mut Joints<'_, '_>),
    game: &Gameplay,
    materials: &mut Assets<SourceMaterial>,
    transform: Transform,
) {
    if let Some(bones) = &mut shown.bones
        && let Some(Parts::Ready {
            moving: Some(moving),
            ..
        }) = parts.get(&wanted.model)
    {
        moving.update(
            bones,
            (wanted.playing.as_ref(), &wanted.hidden_bones, transform),
            (&mut *queries.0, &mut *queries.1),
        );
    }
    let seen = if wanted.visible {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for (entity, _) in &shown.draws {
        if let Ok((mut at, mut visibility)) = queries.0.get_mut(*entity) {
            at.set_if_neq(transform);
            visibility.set_if_neq(seen);
        }
    }
    let lighting = game.world.lighting.as_deref();
    let outdated = (shown.lit).is_none_or(|(at, lamps)| {
        at.distance_squared(wanted.origin) >= 1.
            || lighting.is_some_and(|l| l.styles.changed_since(lamps))
    });
    if outdated || shown.tint != wanted.tint || shown.glow_tint != wanted.glow_tint {
        let lamps = paint_shown(shown, wanted, game, materials);
        (shown.lit, shown.tint, shown.glow_tint) =
            (Some((wanted.origin, lamps)), wanted.tint, wanted.glow_tint);
    }
}

fn paint_shown(
    shown: &Shown,
    wanted: &LooseModel,
    game: &Gameplay,
    materials: &mut Assets<SourceMaterial>,
) -> StyleMark {
    let state = game
        .world
        .lighting
        .as_deref()
        .map(|l| l.state_at(wanted.origin));
    let lamps = state.as_ref().map(|s| s.mark).unwrap_or_default();
    let light = state.map(|s| rendering::ModelLighting::from_state(&s, false));
    for ((_, material), &base_glow) in shown.draws.iter().zip(&shown.base_self_illum) {
        if let Some(mut material) = materials.get_mut(material) {
            if let Some(light) = &light {
                material.lighting = *light;
            }
            let glows = material.self_illum.w > 0.5;
            let (tint, glow) = paint(wanted.tint, glows.then_some(base_glow), wanted.glow_tint);
            material.tint = tint.extend(material.tint.w);
            if let Some(glow) = glow {
                material.self_illum = glow.extend(material.self_illum.w);
            }
        }
    }
    lamps
}

/// The material's tint and, for one with glowing areas (`own_glow`), their tint. The shader
/// multiplies the glow by the tint too, which is divided out here.
fn paint(tint: [f32; 3], own_glow: Option<Vec3>, glow: Option<[f32; 3]>) -> (Vec3, Option<Vec3>) {
    let tint = Vec3::from_array(tint);
    let Some(own) = own_glow else {
        return (tint, None);
    };
    // A tint of 0 would take the glow with it; this one is still black.
    let tint = tint.max(Vec3::splat(0.02));
    let glow = glow.map_or(own, Vec3::from_array);
    (tint, Some(glow / tint.powf(2.2)))
}

#[derive(Component)]
struct LooseDraw;

fn spawn(
    commands: &mut Commands,
    (parts, skeleton): (&[ModelPart], Option<&Skeleton>),
    materials: &mut Assets<SourceMaterial>,
    transform: Transform,
) -> Draws {
    let mut draws = Vec::with_capacity(parts.len());
    for (mesh, material) in parts {
        // Its own copy, for its light and colour.
        let Some(own) = materials.get(material).cloned() else {
            continue;
        };
        let own = materials.add(own);
        let mut entity = commands.spawn((
            LooseDraw,
            Mesh3d(mesh.clone()),
            MeshMaterial3d(own.clone()),
            transform,
            RenderLayers::layer(LAYER),
        ));
        if let Some(skeleton) = skeleton {
            entity.insert(skeleton.component());
        }
        draws.push((entity.id(), own));
    }
    draws
}

/// Starts reading a model through the running map's content.
fn load(
    model: &str,
    console: &Console,
    bc: bool,
    (props, cache): (&mut RuntimeProps, &ModelCache),
) -> Parts {
    let slot = Slot::default();
    let (vfs, known) = (props.vfs().clone(), props.known(cache));
    let config = console.source.config.clone();
    let (name, out) = (model.to_owned(), slot.clone());
    let started = crate::priority::spawn_background("hl2-loose-model", move || {
        let loaded = read(&vfs, &name, &known, &config, bc).map_err(|e| format!("{e:#}"));
        *out.lock().expect("loose model") = Some(loaded);
    });
    match started {
        Ok(_) => Parts::Loading(slot),
        Err(error) => {
            bevy::log::warn!("{model}: {error}");
            Parts::Failed
        }
    }
}

fn read(
    vfs: &source_assets::vpk::Vfs,
    model: &str,
    known: &crate::runtime_props::Known,
    config: &hl2_ui::config::Config,
    bc: bool,
) -> anyhow::Result<Loaded> {
    let video = &config.video;
    let surfaces = effects::read_effect_model_lod(vfs, model, 0, video.root_lod())?;
    let names: BTreeSet<String> = surfaces.iter().map(|s| s.material.clone()).collect();
    let options = (video.picmip(), video.hdr.is_hdr(), bc);
    let missing = names.difference(&known.def_names);
    let (materials, errors) = crate::assets::load_materials(vfs, missing, options);
    for error in errors {
        bevy::log::warn!("{model}: {error}");
    }
    let (images, definitions) = rendering::model_cache::prebuild_materials(
        materials,
        &known.textures,
        video.texture_sampling().0,
    );
    let triangles = surfaces.iter().flat_map(|surface| {
        let corner = |i: &u32| surface.vertices[*i as usize].position;
        let (corners, _) = surface.indices.as_chunks::<3>();
        corners.iter().map(move |ends| ends.each_ref().map(corner))
    });
    let triangles = triangles.collect();
    let known_defs = [&definitions, &known.defs];
    let moving = Moving::read(vfs, model, video.root_lod(), known_defs);
    let moving = moving.unwrap_or_else(|error| {
        bevy::log::warn!("{model}: no sequences: {error:#}");
        None
    });
    let models = BTreeMap::from([(model.to_owned(), surfaces)]);
    let mut built = effects::prebuild_models(models, &definitions, &known.defs);
    Ok(Loaded {
        images,
        definitions,
        meshes: built.remove(model).unwrap_or_default(),
        triangles,
        moving: moving.map(Box::new),
    })
}

/// Turns a finished load into meshes and materials.
fn install(
    parts: &mut Parts,
    model: &str,
    cache: &mut ModelCache,
    (meshes, materials, images): (
        &mut Assets<Mesh>,
        &mut Assets<SourceMaterial>,
        &mut Assets<Image>,
    ),
) {
    let Parts::Loading(slot) = parts else { return };
    let Some(result) = slot.lock().expect("loose model").take() else {
        return;
    };
    *parts = match result {
        Ok(loaded) => {
            cache.add_prebuilt_materials(images, loaded.images, loaded.definitions);
            let ready = loaded.meshes.into_iter().map(|(name, mesh)| {
                let material = effects::part_material(&name, cache, materials);
                (meshes.add(mesh), material)
            });
            Parts::Ready {
                still: ready.collect(),
                triangles: loaded.triangles,
                moving: loaded.moving,
            }
        }
        Err(error) => {
            bevy::log::warn!("{model}: {error}");
            Parts::Failed
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the shader makes of a material's glow tint: it multiplies it by the gamma tint.
    fn seen(tint: Vec3, glow: Option<Vec3>) -> Vec3 {
        glow.unwrap() * tint.powf(2.2)
    }

    #[test]
    fn a_glow_shows_as_given_whatever_the_tint() {
        let own = Vec3::new(0.9, 0.8, 0.7);
        let given = [0.0, 1.0, 0.25];
        let tints = [[1.; 3], [0.; 3], [2.; 3], [2., 0., 0.], [2.8, 1.25, 0.3]];
        for tint in tints {
            for (glow, wanted) in [(Some(given), Vec3::from_array(given)), (None, own)] {
                let (material, illum) = paint(tint, Some(own), glow);
                let off = (seen(material, illum) - wanted).abs().max_element();
                assert!(off < 1e-3, "tint {tint:?} glow {glow:?}: {off}");
            }
        }
    }

    #[test]
    fn an_untinted_model_keeps_its_glow_and_one_without_glow_keeps_its_tint() {
        let own = Vec3::new(0.9, 0.8, 0.7);
        assert_eq!(paint([1.; 3], Some(own), None), (Vec3::ONE, Some(own)));
        assert_eq!(paint([0.; 3], None, None), (Vec3::ZERO, None));
    }

    #[test]
    fn a_model_is_shown_moved_and_taken_away_by_its_name() {
        let mut models = LooseModels::default();
        assert!(models.idle());
        let at = |x: f32| LooseModel {
            model: "models/a.mdl".into(),
            origin: glam::Vec3::X * x,
            rotation: glam::Quat::IDENTITY,
            tint: [1.; 3],
            glow_tint: None,
            visible: true,
            playing: None,
            hidden_bones: Vec::new(),
        };
        models.show("one", at(1.));
        models.show("two", at(2.));
        models.show("one", at(3.));
        assert_eq!(models.wanted.len(), 2);
        assert_eq!(models.wanted["one"], at(3.));
        // Not read yet.
        assert!(models.triangles("one").is_none());
        let read: Triangles = Arc::new([[glam::Vec3::ZERO; 3]]);
        assert!(models.sequences("one").is_none());
        let ready = Parts::Ready {
            still: Vec::new(),
            triangles: read,
            moving: None,
        };
        models.parts.insert("models/a.mdl".into(), ready);
        assert_eq!(models.triangles("two").unwrap().len(), 1);
        // Without bones there is nothing to play, and no asking makes it move.
        assert!(models.sequences("one").unwrap().is_empty());
        let mut asked = at(3.);
        asked.playing = Some(Playing {
            sequence: "open".into(),
            seconds: 0.,
        });
        assert!(!asked.moves(models.parts.get("models/a.mdl")));
        models.remove("one");
        assert!(models.triangles("one").is_none() && !models.idle());
    }
}
