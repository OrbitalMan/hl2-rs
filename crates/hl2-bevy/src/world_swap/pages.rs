//! The light of a swap: which lightmap pages are new, which only got other light, and what else
//! shines otherwise on the running map.
use super::version::Version;
use crate::gameplay::Gameplay;
use crate::rendering::LightmapPages;
use anyhow::{Result, bail};
use bevy::prelude::{Assets, Image};
use modkit_core::lighting::LightingData;
use modkit_core::world_extension::ModelAmbient;
use modkit_core::{Lightmap, World};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub(super) type Pages = Vec<Arc<Lightmap>>;
/// Lightmap pages by their places.
pub(super) type ChangedPages = Vec<(usize, Arc<Lightmap>)>;

/// The switched light of a page: where each face lies on it and its styles' samples.
fn switched(world: &World, page: usize) -> impl Iterator<Item = impl PartialEq + '_> {
    let faces = world.lightmap_styles.iter().filter(move |f| f.page == page);
    faces.map(|f| ((f.x, f.y, f.width, f.height), &f.styles, &f.bump_styles))
}

/// Whether page `a` of one world and `b` of another have the same light, switched light included.
fn same_page((one, a): (&World, usize), (other, b): (&World, usize)) -> bool {
    let (p, q) = (&one.lightmaps[a], &other.lightmaps[b]);
    let alike = Arc::ptr_eq(p, q)
        || (p.width, p.height) == (q.width, q.height) && p.rgba == q.rgba && p.bump == q.bump;
    alike && switched(one, a).eq(switched(other, b))
}

/// Those of the map's own pages whose light differs, as the new version has them.
pub(super) fn changed_pages(old: &World, new: &World, base: usize) -> ChangedPages {
    let changed = (0..base).filter(|&i| !same_page((old, i), (new, i)));
    changed.map(|i| (i, new.lightmaps[i].clone())).collect()
}

/// What a page past the map's own must have for another to take its number: its size, and the faces
/// of entities where they lie on it. An entity whose face got another number would be another one
/// and come anew; the faces of the world are replaced without anyone noticing.
type Layout = (u16, u16, bool, u64);

/// The layouts of all pages from `base` on.
fn layouts(version: &Version, base: usize) -> Vec<Layout> {
    let pages = &version.world.lightmaps[base..];
    let sizes = pages
        .iter()
        .map(|p| (p.width, p.height, p.bump.is_some(), 0));
    let mut layouts: Vec<Layout> = sizes.collect();
    let models = version.entities.iter().filter_map(|e| e.brush.as_ref());
    for surface in models.flat_map(|m| &m.surfaces) {
        let page = surface.lightmap.and_then(|page| page.checked_sub(base));
        let Some((.., sum)) = page.and_then(|page| layouts.get_mut(page)) else {
            continue;
        };
        for triangle in surface.indices.as_chunks::<3>().0 {
            let mut one = DefaultHasher::new();
            for v in triangle.map(|i| &surface.vertices[i as usize]) {
                v.position.to_array().map(f32::to_bits).hash(&mut one);
                v.light_uv.to_array().map(f32::to_bits).hash(&mut one);
            }
            // In any order.
            *sum = sum.wrapping_add(one.finish());
        }
    }
    layouts
}

/// The pages of both versions past the map's own, in the live map's numbers.
pub(super) struct Numbered {
    pub(super) old: Vec<usize>,
    pub(super) new: Vec<usize>,
    /// The pages the live map lacks, which follow its last.
    pub(super) added: Pages,
    /// Those on which only the light is another.
    pub(super) relit: ChangedPages,
}

/// `live`: the live numbers of the old pages if they are not in order, how many pages the map has
/// of its own, and how many there are.
pub(super) fn number_pages(
    (old, new): (&Version, &Version),
    (known, base, live_pages): (Option<Vec<usize>>, usize, usize),
) -> Result<Numbered> {
    let old_pages = known.unwrap_or_else(|| (base..live_pages).collect());
    let count = new.world.lightmaps.len() - base;
    if old_pages.len() != old.world.lightmaps.len() - base {
        bail!("the running map has other lightmap pages than its extensions make");
    }
    let same = |page: usize| {
        let mut known = 0..old_pages.len();
        known.find(|i| same_page((&old.world, base + i), (&new.world, page)))
    };
    let same: Vec<Option<usize>> = (base..base + count).map(same).collect();
    let mut relit = Vec::new();
    let mut added = Vec::new();
    // The pages that go, the first last.
    let mut free = HashMap::<Layout, Vec<usize>>::new();
    let mut wanted = Vec::new();
    if same.iter().any(Option::is_none) {
        let gone = layouts(old, base).into_iter().enumerate().rev();
        for (i, layout) in gone.filter(|(i, _)| !same.contains(&Some(*i))) {
            free.entry(layout).or_default().push(old_pages[i]);
        }
        wanted = layouts(new, base);
    }
    let pages = same.iter().zip(base..).map(|(same, page)| {
        if let Some(same) = same {
            return old_pages[*same];
        }
        let light = new.world.lightmaps[page].clone();
        if let Some(live) = free.get_mut(&wanted[page - base]).and_then(Vec::pop) {
            relit.push((live, light));
            return live;
        }
        added.push(light);
        live_pages + added.len() - 1
    });
    let new = pages.collect();
    Ok(Numbered {
        old: old_pages,
        new,
        added,
        relit,
    })
}

/// The light of the map's own that a swap brings besides its faces'.
pub(super) struct OwnLight {
    lighting: Option<Arc<LightingData>>,
    models: BTreeMap<usize, ModelAmbient>,
    /// How many entities the map has of its own.
    entities: usize,
}

impl OwnLight {
    /// Of the `new` version, whose samples and models' light may be those of before, for a map
    /// with as many `entities` of its own.
    pub(super) fn of(new: &World, entities: usize) -> Self {
        Self {
            lighting: new.lighting.clone(),
            models: new.model_ambient.clone(),
            entities,
        }
    }

    /// Gives the running map what differs.
    pub(super) fn install(self, game: &mut Gameplay) {
        let live = &game.world;
        let alike = match (&self.lighting, &live.lighting) {
            (Some(a), Some(b)) => {
                Arc::ptr_eq(a, b) || a.lights == b.lights && a.ambient == b.ambient
            }
            (a, b) => a.is_none() && b.is_none(),
        };
        let other = |(id, light): &(usize, ModelAmbient)| live.model_ambient.get(id) != Some(light);
        let own = live.model_ambient.range(..self.entities).map(|(id, _)| *id);
        let gone: Vec<_> = own.filter(|id| !self.models.contains_key(id)).collect();
        let models: Vec<_> = self.models.into_iter().filter(other).collect();
        if alike && models.is_empty() && gone.is_empty() {
            return;
        }
        let world = Arc::make_mut(&mut game.world);
        world.model_ambient.extend(models);
        for id in gone {
            world.model_ambient.remove(&id);
        }
        if !alike {
            if let Some(lighting) = &self.lighting {
                lighting.styles.set(game.scene.lightstyles.values());
            }
            world.lighting = self.lighting;
        }
    }
}

/// Replaces the light of pages that keep their numbers.
pub(super) fn relight(
    relit: ChangedPages,
    game: &mut Gameplay,
    (pages, images): (&mut LightmapPages, &mut Assets<Image>),
) {
    if relit.is_empty() {
        return;
    }
    let world = Arc::make_mut(&mut game.world);
    for (index, page) in relit {
        if let Some(slot) = world.lightmaps.get_mut(index) {
            pages.replace(index, &page, images);
            *slot = page;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::entities::Added;
    use super::*;
    use modkit_core::{BrushModel, StyledLightmap, Surface, Vertex};

    fn page(texel: u16) -> Arc<Lightmap> {
        Arc::new(Lightmap {
            width: 1,
            height: 1,
            rgba: vec![texel; 4],
            bump: None,
        })
    }

    fn version(pages: &[u16], switched: Vec<StyledLightmap>) -> Version {
        Version {
            world: World {
                lightmaps: pages.iter().map(|t| page(*t)).collect(),
                lightmap_styles: switched,
                ..World::default()
            },
            layered: Vec::new(),
            entities: Vec::new(),
            removed_props: Default::default(),
        }
    }

    /// A triangle on a page, `at` a place on it and in the map.
    fn face(page: usize, at: f32) -> Surface {
        let corner = |n: u32| {
            let n = n as f32;
            Vertex {
                position: glam::Vec3::new(n, n * n, at),
                uv: glam::Vec2::ZERO,
                color: [255; 4],
                light_uv: glam::Vec2::new(at, n),
                skin: None,
                normal: glam::Vec3::ZERO,
            }
        };
        Surface {
            background: false,
            material: "wall".into(),
            vertices: (0..3).map(corner).collect(),
            indices: vec![0, 1, 2],
            lightmap: Some(page),
            flex_source: None,
        }
    }

    #[test]
    fn a_page_whose_switched_light_alone_changes_takes_it() {
        let lit = |page: usize, light: f32| StyledLightmap {
            page,
            styles: vec![(0, vec![[1.; 3]]), (64, vec![[light; 3]])],
            ..StyledLightmap::default()
        };
        // Page 0 is the map's own; the live map has the extensions' two as 5 and 7.
        let old = version(&[0, 1, 2], vec![lit(1, 1.), lit(2, 1.)]);
        let live = || (Some(vec![5, 7]), 1, 9);
        // The same light in another order, one of them switched otherwise.
        let new = version(&[0, 2, 1], vec![lit(1, 1.), lit(2, 0.5)]);
        let numbered = number_pages((&old, &new), live()).unwrap();
        assert_eq!((numbered.old, numbered.new), (vec![5, 7], vec![7, 5]));
        let relit = |numbered: &[(usize, Arc<Lightmap>)]| {
            let relit = numbered.iter().map(|(at, _)| *at);
            relit.collect::<Vec<_>>()
        };
        assert_eq!((numbered.added.len(), relit(&numbered.relit)), (0, vec![5]));
        let plain = version(&[0, 2, 1], vec![lit(1, 1.)]);
        let numbered = number_pages((&old, &plain), live()).unwrap();
        assert_eq!(
            (numbered.new, relit(&numbered.relit)),
            (vec![7, 5], vec![5])
        );
        assert!(number_pages((&old, &new), (None, 1, 9)).is_err());
    }

    /// New light is no reason to make an entity anew whose faces lie as they did; other faces on
    /// its page, or a page of another size, are.
    #[test]
    fn a_page_with_the_same_faces_of_entities_keeps_its_number_and_takes_the_light() {
        let with = |pages: &[u16], faces: &[(usize, f32)]| {
            let mut version = version(pages, Vec::new());
            let door = |(page, at): &(usize, f32)| Added {
                brush: Some(BrushModel {
                    surfaces: vec![face(*page, *at)],
                    ..BrushModel::default()
                }),
                entity: modkit_core::Entity {
                    properties: Vec::new(),
                },
                background: false,
                instance: None,
                ambient: None,
            };
            version.entities = faces.iter().map(door).collect();
            version
        };
        let old = with(&[0, 1, 2], &[(1, 0.1), (1, 0.2), (2, 0.3)]);
        let number = |old: &Version, new: &Version| {
            let numbered = number_pages((old, new), (Some(vec![5, 7]), 1, 9)).unwrap();
            let relit = numbered.relit.iter().map(|(at, page)| (*at, page.rgba[0]));
            (numbered.new, relit.collect::<Vec<_>>())
        };
        // The faces of both, in another order.
        let mut relit = with(&[0, 8, 9], &[(1, 0.3), (2, 0.2), (2, 0.1)]);
        let both = (vec![7, 5], vec![(7, 8), (5, 9)]);
        assert_eq!(number(&old, &relit), both);
        // A wall that comes to a page makes no difference.
        relit.world.surfaces.push(face(2, 0.9));
        assert_eq!(number(&old, &relit), both);
        let moved = with(&[0, 8, 2], &[(1, 0.1), (1, 0.25), (2, 0.3)]);
        assert_eq!(number(&old, &moved), (vec![9, 7], vec![]));
        let mut wider = with(&[0, 8, 2], &[(1, 0.1), (1, 0.2), (2, 0.3)]);
        Arc::make_mut(&mut wider.world.lightmaps[1]).width = 2;
        assert_eq!(number(&old, &wider), (vec![9, 7], vec![]));
        // Two with the same faces: one place can be given once.
        let twice = with(&[0, 8, 9], &[(1, 0.3), (2, 0.3)]);
        assert_eq!(number(&old, &twice), (vec![7, 9], vec![(7, 8)]));
        // Pages of walls alone take each other's in their order.
        let walls = [with(&[0, 1, 2], &[]), with(&[0, 8, 9], &[])];
        let in_order = (vec![5, 7], vec![(5, 8), (7, 9)]);
        assert_eq!(number(&walls[0], &walls[1]), in_order);
    }

    /// Light of samples or of the map's own models alone is enough to be taken.
    #[test]
    fn samples_and_models_of_the_map_take_their_light_alone() {
        let world = |sample: f32, model: f32| {
            let cube = [glam::Vec3::splat(sample); 6];
            let position = [0; 3];
            World {
                lighting: Some(Arc::new(LightingData {
                    ambient: vec![modkit_core::lighting::AmbientSample { cube, position }],
                    ..Default::default()
                })),
                model_ambient: [(3, ambient(model))].into(),
                ..World::default()
            }
        };
        fn ambient(light: f32) -> ModelAmbient {
            ModelAmbient {
                cube: [glam::Vec3::splat(light); 6],
                ..Default::default()
            }
        }
        let shown = |game: &Gameplay| {
            let sample = game.world.lighting.as_ref().unwrap().ambient[0].cube[0].x;
            (sample, game.world.model_ambient[&3].cube[0].x)
        };
        let mut game = Gameplay::synthetic(world(1., 1.));
        for (sample, model) in [(2., 1.), (2., 3.), (4., 3.)] {
            OwnLight::of(&world(sample, model), 4).install(&mut game);
            assert_eq!(shown(&game), (sample, model));
        }
        // What is the same leaves the running map alone.
        let before = game.world.clone();
        OwnLight::of(&world(4., 3.), 4).install(&mut game);
        assert!(Arc::ptr_eq(&before, &game.world));
        // One that had none gets it, and loses it with the extension; what is not the map's own
        // keeps its light.
        let all = &mut Arc::make_mut(&mut game.world).model_ambient;
        all.extend([(1, ambient(5.)), (4, ambient(6.))]);
        let bare = World {
            model_ambient: [(2, ambient(7.))].into(),
            ..world(4., 3.)
        };
        OwnLight::of(&bare, 4).install(&mut game);
        let lit: Vec<usize> = game.world.model_ambient.keys().copied().collect();
        assert_eq!(lit, [2, 4]);
    }
}
