//! Loose models in a sequence. What they need for it, the unposed mesh with its bone weights
//! and the rig, is read with the model, but goes to the graphics card with the first sequence
//! that is asked for. Each model has bones of its own, and they are posed only while its
//! sequence runs: at the end of one that does not loop the last pose stays.
use super::{LooseDraw, MapMaterials, Playing};
use crate::effects::{self, ModelPart};
use crate::gpu_skinning::{self, Skeleton};
use crate::rendering::{SourceMaterial, lod::apply_skin_attributes};
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::{
    Assets, Commands, DetectChangesMut, Entity, Handle, Mesh, Query, Transform, Visibility, With,
    Without,
};
use modkit_core::animation::{Clip, Rig, sequence_flags};
use source_assets::{animation, vpk::Vfs};
use std::collections::BTreeMap;

/// A sequence a model can play by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Sequence {
    pub name: String,
    pub seconds: f32,
    pub looping: bool,
}

pub(super) struct Moving {
    rig: Rig,
    pub(super) sequences: Vec<Sequence>,
    meshes: Vec<(String, Mesh)>,
    parts: Vec<ModelPart>,
    /// Unposed triangles with each vertex's primary bone index, for filtering hidden-bone outlines.
    skinned_triangles: Vec<([glam::Vec3; 3], [Option<u8>; 3])>,
}

/// The bones of one model.
pub(super) struct Bones {
    root: Entity,
    pub(super) skeleton: Skeleton,
    posed: Option<Playing>,
    hidden: Vec<String>,
    initialized: bool,
    last_pose: Vec<glam::Mat4>,
}

fn seconds(clip: &Clip) -> f32 {
    clip.frames.len().saturating_sub(1) as f32 / clip.fps.max(0.01)
}

/// The sequences of a rig in the model's order, without those that only add to another one.
fn alone(rig: &Rig, names: &[String]) -> Vec<Sequence> {
    let clips = names.iter().filter_map(|name| rig.clip(name));
    clips
        .filter(|(_, clip)| clip.layer.flags & sequence_flags::DELTA == 0)
        .map(|(name, clip)| Sequence {
            name: name.to_owned(),
            seconds: seconds(clip),
            looping: clip.looping,
        })
        .collect()
}

impl Moving {
    /// Reads it on a worker thread; `None` for a model without bones to move.
    pub(super) fn read(
        vfs: &Vfs,
        model: &str,
        root_lod: usize,
        definitions: [&BTreeMap<String, crate::assets::MaterialData>; 2],
    ) -> anyhow::Result<Option<Self>> {
        let names = animation::sequence_names(vfs, model)?;
        let rig = animation::load(vfs, model, &names.iter().cloned().collect())?;
        if rig.bones.is_empty() || rig.bones.len() >= 256 {
            return Ok(None);
        }
        let surfaces = source_assets::models::read_model_lod(vfs, model, 0, root_lod)?;
        let skinned_triangles: Vec<([glam::Vec3; 3], [Option<u8>; 3])> = surfaces
            .iter()
            .flat_map(|surface| {
                let (corners, _) = surface.indices.as_chunks::<3>();
                corners.iter().map(move |ends| {
                    let positions = ends
                        .each_ref()
                        .map(|i| surface.vertices[*i as usize].position);
                    let bones = ends.each_ref().map(|i| {
                        surface.vertices[*i as usize]
                            .skin
                            .as_ref()
                            .and_then(|s| s.bones.first().copied())
                    });
                    (positions, bones)
                })
            })
            .collect();
        let skins: Vec<Vec<_>> = surfaces
            .iter()
            .map(|s| s.vertices.iter().map(|v| (v.position, v.skin.clone())))
            .map(Iterator::collect)
            .collect();
        let models = BTreeMap::from([(model.to_owned(), surfaces)]);
        let [new, known] = definitions;
        let mut built = effects::prebuild_models(models, new, known);
        let mut meshes = built.remove(model).unwrap_or_default();
        for ((_, mesh), skin) in meshes.iter_mut().zip(&skins) {
            // One more joint than bones: for vertices without weights.
            apply_skin_attributes(mesh, skin, rig.bones.len() + 1);
        }
        Ok(Some(Self {
            sequences: alone(&rig, &names),
            rig,
            meshes,
            parts: Vec::new(),
            skinned_triangles,
        }))
    }

    pub(super) fn knows(&self, sequence: &str) -> bool {
        let named = |s: &Sequence| s.name.eq_ignore_ascii_case(sequence);
        self.sequences.iter().any(named)
    }

    /// The meshes on the graphics card, put there the first time.
    pub(super) fn parts(&mut self, (cache, meshes, materials): MapMaterials<'_>) -> &[ModelPart] {
        for (material, mesh) in std::mem::take(&mut self.meshes) {
            let material = effects::part_material(&material, cache, materials);
            self.parts.push((meshes.add(mesh), material));
        }
        &self.parts
    }

    pub(super) fn bones(
        &self,
        commands: &mut Commands,
        binds: &mut Assets<SkinnedMeshInverseBindposes>,
        transform: Transform,
    ) -> Bones {
        let root = commands.spawn((LooseDraw, transform, Visibility::Inherited));
        let root = root.id();
        Bones {
            root,
            skeleton: Skeleton::spawn(commands, binds, &self.rig, 1., root),
            posed: None,
            hidden: Vec::new(),
            initialized: false,
            last_pose: Vec::new(),
        }
    }

    /// Triangles excluding any vertex weighted to a bone in `hidden` (or its descendants).
    pub(super) fn triangles_without(&self, hidden: &[String]) -> super::Triangles {
        let mask = self.hidden_mask(hidden);
        let kept: Vec<[glam::Vec3; 3]> = self
            .skinned_triangles
            .iter()
            .filter(|(_, bones)| {
                !bones
                    .iter()
                    .flatten()
                    .any(|&b| mask.get(usize::from(b)) == Some(&true))
            })
            .map(|(tri, _)| *tri)
            .collect();
        std::sync::Arc::from(kept)
    }

    /// The current animated pose `(position, rotation)` of `bone` in model space.
    pub(super) fn bone_pose(&self, bones: &Bones, name: &str) -> Option<(glam::Vec3, glam::Quat)> {
        let idx = self
            .rig
            .bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case(name))?;
        let matrix = *bones.last_pose.get(idx)?;
        let (_, rotation, translation) = matrix.to_scale_rotation_translation();
        Some((translation, rotation))
    }

    /// The current animated pose `(position, rotation)` of `attachment` in model space.
    pub(super) fn attachment_pose(
        &self,
        bones: &Bones,
        name: &str,
    ) -> Option<(glam::Vec3, glam::Quat)> {
        let attachment = self.rig.attachment(name)?;
        let matrix = self.rig.attachment_matrix(&bones.last_pose, attachment)?;
        let (_, rotation, translation) = matrix.to_scale_rotation_translation();
        Some((translation, rotation))
    }

    /// Marks every bone named in `hidden` (case-insensitive) and all of its descendants.
    fn hidden_mask(&self, hidden: &[String]) -> Vec<bool> {
        let mut mask: Vec<bool> = self
            .rig
            .bones
            .iter()
            .map(|b| hidden.iter().any(|h| b.name.eq_ignore_ascii_case(h)))
            .collect();
        if mask.iter().any(|&m| m) {
            for _ in 0..mask.len() {
                let mut changed = false;
                for (i, bone) in self.rig.bones.iter().enumerate() {
                    if !mask[i] && bone.parent.is_some_and(|p| mask.get(p) == Some(&true)) {
                        mask[i] = true;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        mask
    }

    /// The pose of a moment: none when it and the hidden bones match what is already there.
    fn pose(
        &self,
        bones: &mut Bones,
        playing: Option<&Playing>,
        hidden: &[String],
    ) -> Option<Vec<glam::Mat4>> {
        let clamped = playing.and_then(|playing| {
            let (name, clip) = self.rig.clip(&playing.sequence)?;
            let mut now = playing.clone();
            if !clip.looping {
                now.seconds = now.seconds.min(seconds(clip));
            }
            Some((name, now))
        });
        let target = clamped.as_ref().map(|(_, now)| now.clone());
        if bones.initialized && bones.posed == target && bones.hidden == hidden {
            return None;
        }
        let pose = match &clamped {
            Some((name, now)) => self.rig.matrices(name, now.seconds),
            None => match self.sequences.first() {
                Some(first) => self.rig.matrices(&first.name, 0.),
                None => self
                    .rig
                    .bones
                    .iter()
                    .map(|b| b.inverse_bind.inverse())
                    .collect(),
            },
        };
        bones.posed = target;
        bones.hidden = hidden.to_vec();
        bones.initialized = true;
        bones.last_pose = pose.clone();
        Some(pose)
    }

    pub(super) fn update(
        &self,
        bones: &mut Bones,
        (playing, hidden, transform): (Option<&Playing>, &[String], Transform),
        (roots, joints): (&mut Roots, &mut Joints),
    ) {
        if let Ok((mut at, _)) = roots.get_mut(bones.root) {
            at.set_if_neq(transform);
        }
        if bones
            .skeleton
            .joints
            .first()
            .is_some_and(|j| !joints.contains(*j))
        {
            return;
        }
        let Some(pose) = self.pose(bones, playing, hidden) else {
            return;
        };
        let mask = self.hidden_mask(hidden);
        let bones = bones.skeleton.joints.iter().zip(&self.rig.bones);
        for (i, ((joint, bone), matrix)) in bones.zip(&pose).enumerate() {
            if let Ok(mut at) = joints.get_mut(*joint) {
                let next = if mask[i] {
                    Transform::from_scale(bevy::prelude::Vec3::ZERO)
                } else {
                    let matrix = *matrix * bone.inverse_bind.inverse();
                    Transform::from_matrix(gpu_skinning::convert(matrix, 1.))
                };
                at.set_if_neq(next);
            }
        }
    }
}

impl Bones {
    /// With the draws gone, the bones.
    pub(super) fn despawn(&self, commands: &mut Commands) {
        commands.entity(self.root).try_despawn();
    }
}

pub(super) type Roots<'w, 's> =
    Query<'w, 's, (&'static mut Transform, &'static mut Visibility), With<LooseDraw>>;
pub(super) type Joints<'w, 's> =
    Query<'w, 's, &'static mut Transform, (With<gpu_skinning::Joint>, Without<LooseDraw>)>;

/// The materials of a model's draws, and what draws them.
pub(super) type Draws = Vec<(Entity, Handle<SourceMaterial>)>;

#[cfg(test)]
mod tests {
    use super::*;
    use modkit_core::animation::{Bone, ClipLayer, Pose};

    fn clip(looping: bool, flags: u32) -> Clip {
        let at = |x: f32| {
            vec![Pose {
                position: glam::Vec3::X * x,
                rotation: glam::Quat::IDENTITY,
            }]
        };
        Clip {
            events: Vec::new(),
            fps: 10.,
            looping,
            frames: vec![at(0.), at(10.), at(20.)],
            layer: ClipLayer {
                flags,
                ..ClipLayer::default()
            },
        }
    }

    fn moving() -> Moving {
        let bone = Bone {
            name: "root".into(),
            parent: None,
            bind: Pose {
                position: glam::Vec3::ZERO,
                rotation: glam::Quat::IDENTITY,
            },
            inverse_bind: glam::Mat4::IDENTITY,
        };
        let clips = [
            ("open", clip(false, 0)),
            ("hover", clip(true, 0)),
            ("lean", clip(false, sequence_flags::DELTA)),
        ];
        let rig = Rig {
            bones: vec![bone],
            clips: clips.map(|(name, clip)| (name.to_owned(), clip)).into(),
            ..Default::default()
        };
        let names = ["open", "lean", "hover"].map(str::to_owned);
        Moving {
            sequences: alone(&rig, &names),
            rig,
            meshes: Vec::new(),
            parts: Vec::new(),
            skinned_triangles: Vec::new(),
        }
    }

    #[test]
    fn sequences_are_listed_in_order_without_layers() {
        let moving = moving();
        let told = |s: &Sequence| (s.name.clone(), s.seconds, s.looping);
        let listed: Vec<_> = moving.sequences.iter().map(told).collect();
        assert_eq!(
            listed,
            [("open".into(), 0.2, false), ("hover".into(), 0.2, true)]
        );
        assert!(moving.knows("Open") && !moving.knows("lean"));
    }

    #[test]
    fn one_that_does_not_loop_keeps_its_last_pose_without_work() {
        let moving = moving();
        let mut bones = Bones {
            root: Entity::PLACEHOLDER,
            skeleton: Skeleton {
                joints: Vec::new(),
                inverse_bindposes: Handle::default(),
            },
            posed: None,
            hidden: Vec::new(),
            initialized: false,
            last_pose: Vec::new(),
        };
        let mut pose = |sequence: &str, seconds: f32| {
            let playing = Playing {
                sequence: sequence.into(),
                seconds,
            };
            let pose = moving.pose(&mut bones, Some(&playing), &[]);
            pose.map(|m| m[0].transform_point3(glam::Vec3::ZERO).x.round())
        };
        assert_eq!(pose("open", 0.1), Some(10.));
        assert_eq!(pose("open", 0.5), Some(20.));
        assert_eq!(pose("open", 0.9), None);
        assert_eq!(pose("hover", 0.1), Some(10.));
        assert_eq!(pose("hover", 0.3), Some(10.));
        // Unknown sequence falls back to default standing pose once, then caches.
        assert_eq!(pose("nothing", 0.3), Some(0.));
        assert_eq!(pose("nothing", 0.6), None);
    }

    #[test]
    fn hidden_mask_collapses_named_bone_and_its_descendants() {
        let mut m = moving();
        m.rig.bones.push(Bone {
            name: "Scanner.Tail".into(),
            parent: Some(0),
            bind: Pose {
                position: glam::Vec3::ZERO,
                rotation: glam::Quat::IDENTITY,
            },
            inverse_bind: glam::Mat4::IDENTITY,
        });
        m.rig.bones.push(Bone {
            name: "Scanner.TailTip".into(),
            parent: Some(1),
            bind: Pose {
                position: glam::Vec3::ZERO,
                rotation: glam::Quat::IDENTITY,
            },
            inverse_bind: glam::Mat4::IDENTITY,
        });
        assert_eq!(m.hidden_mask(&["scanner.tail".into()]), [false, true, true]);
        assert_eq!(m.hidden_mask(&[]), [false, false, false]);
    }
}
