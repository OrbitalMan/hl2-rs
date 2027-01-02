//! Presents the light of flat models that move, such as doors, side by side
//! (`modkit_core::lighting::SideLight`), for those the world gives sides.
use crate::gameplay::Gameplay;
use modkit_core::lighting::{Around, LightingData, SideLight};
use modkit_core::world_extension::{ModelAmbient, Sides};
use std::collections::HashMap;

type Pose = (glam::Vec3, glam::Quat);

/// The light of such models, by their entity.
#[derive(Default)]
pub(super) struct SideLights {
    kept: HashMap<usize, Kept>,
    /// The live swaps of the map that it is of.
    swaps: u32,
    #[cfg(test)]
    remade: usize,
}

struct Kept {
    /// Where the model is, and since when.
    pose: Pose,
    since: f64,
    light: SideLight,
}

/// What a model with sides gets where it is.
pub(super) struct Shown {
    pub(super) light: ModelAmbient,
    /// Whether the lamps that a map extension switches are in it.
    pub(super) has_switched: bool,
}

/// The light the world gives entity `id`, and its sides if it has any.
pub(super) fn sides_of(game: &Gameplay, id: usize) -> Option<(&ModelAmbient, &Sides)> {
    let own = game.world.model_ambient.get(&id)?;
    Some((own, own.sides.as_ref()?))
}

impl SideLights {
    pub(super) fn clear(&mut self) {
        self.kept.clear();
    }

    /// Forgets what was made before the last of `swaps`, which may bring other rooms and lamps.
    pub(super) fn follow(&mut self, swaps: u32) {
        if std::mem::replace(&mut self.swaps, swaps) != swaps {
            self.clear();
        }
    }

    /// The light of entity `id` at `pose`, seen from `eye`; `None`: what the world gives it for
    /// itself holds there.
    pub(super) fn shown(
        &mut self,
        (game, data): (&Gameplay, &LightingData),
        id: usize,
        (pose, eye): (Pose, glam::Vec3),
    ) -> Option<Shown> {
        let (own, sides) = sides_of(game, id)?;
        let at_first = |first: &Pose| {
            first.0.distance_squared(pose.0) < 0.01 && first.1.angle_between(pose.1) < 0.002
        };
        if sides.first.as_ref().is_some_and(at_first) {
            return None;
        }
        let around = Around {
            data,
            volumes: &game.world.ambient_volumes,
            value: &|style| game.scene.lightstyles.value(style),
        };
        let new = || SideLight::new(around, (own, sides), pose);
        let now = game.scene.time;
        let kept = self.kept.entry(id).or_insert_with(|| Kept {
            pose,
            since: now,
            light: new(),
        });
        if kept.pose != pose {
            (kept.pose, kept.since) = (pose, now);
        }
        // A tick may have several frames, and a frame several draws, all with one pose: it has
        // stopped when a later tick finds it there.
        if !kept.light.holds(pose, now > kept.since) {
            kept.light = new();
            #[cfg(test)]
            {
                self.remade += 1;
            }
        }
        let (cube, profile) = kept.light.now(around, eye);
        Some(Shown {
            light: ModelAmbient {
                cube,
                profile: Some(profile),
                suppress_self_illum: own.suppress_self_illum,
                ..Default::default()
            },
            has_switched: kept.light.in_volume(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec3};
    use modkit_core::World;
    use modkit_core::world_extension::AmbientVolume;
    use std::sync::Arc;

    /// A room with this much light.
    fn room(light: f32) -> AmbientVolume {
        let sample = ModelAmbient {
            cube: [Vec3::splat(light); 6],
            ..Default::default()
        };
        AmbientVolume {
            min: Vec3::splat(-100.),
            max: Vec3::splat(100.),
            samples: vec![(Vec3::ZERO, sample)],
        }
    }

    /// Door 0 has light of its own where it stands at first, door 1 has none, 2 is no door.
    fn game() -> Gameplay {
        let door = |first| ModelAmbient {
            sides: Some(Sides {
                min: Vec3::new(-2., 0., -50.),
                max: Vec3::new(2., 48., 50.),
                first,
            }),
            ..Default::default()
        };
        let plain = ModelAmbient::default();
        let own = ModelAmbient {
            cube: [Vec3::splat(10.); 6],
            ..door(Some(at(0.)))
        };
        Gameplay::synthetic(World {
            ambient_volumes: vec![room(1.)],
            model_ambient: [(0, own), (1, door(None)), (2, plain)].into(),
            ..Default::default()
        })
    }

    fn at(yaw: f32) -> Pose {
        (Vec3::ZERO, Quat::from_rotation_z(yaw.to_radians()))
    }

    fn light(lights: &mut SideLights, game: &Gameplay, id: usize, yaw: f32) -> Option<f32> {
        let seen = (at(yaw), Vec3::X * 90.);
        let shown = lights.shown((game, &LightingData::default()), id, seen)?;
        assert!(shown.has_switched, "it is in a room");
        Some(shown.light.cube[0].x.round())
    }

    #[test]
    fn a_door_has_light_by_side_but_where_it_has_its_own() {
        let (mut lights, game) = (SideLights::default(), game());
        assert_eq!(light(&mut lights, &game, 0, 0.), None);
        assert_eq!(light(&mut lights, &game, 0, 6.), Some(9.));
        assert_eq!(light(&mut lights, &game, 0, 70.), Some(1.));
        assert_eq!(light(&mut lights, &game, 1, 0.), Some(1.));
        assert_eq!(light(&mut lights, &game, 2, 0.), None);
        assert_eq!(light(&mut lights, &game, 3, 0.), None);
    }

    /// Three frames to a tick with two draws each, then it stands.
    #[test]
    fn a_swing_makes_its_light_anew_every_few_degrees_and_where_it_ends() {
        let (mut lights, mut game) = (SideLights::default(), game());
        for tick in 0..=60 {
            game.scene.time = f64::from(tick) * 0.015;
            (0..6).for_each(|_| _ = light(&mut lights, &game, 1, tick as f32 * 1.5));
        }
        assert!((10..=13).contains(&lights.remade), "{}", lights.remade);
        for tick in 61..100 {
            game.scene.time = f64::from(tick) * 0.015;
            light(&mut lights, &game, 1, 90.);
        }
        assert!(lights.kept[&1].light.holds(at(90.), true));
        assert!(lights.remade <= 14, "{}", lights.remade);
    }

    #[test]
    fn a_standing_door_takes_the_light_that_a_swap_brings() {
        let (mut lights, mut game) = (SideLights::default(), game());
        assert_eq!(light(&mut lights, &game, 1, 30.), Some(1.));
        Arc::make_mut(&mut game.world).ambient_volumes = vec![room(3.)];
        lights.follow(1);
        assert_eq!(light(&mut lights, &game, 1, 30.), Some(3.));
        let remade = lights.remade;
        lights.follow(1);
        light(&mut lights, &game, 1, 30.);
        assert_eq!(lights.remade, remade, "the same swap");
    }
}
