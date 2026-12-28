//! The drones' flashlights: beams like the player's, as light alone. A drone without one costs
//! nothing here.
use super::{Pose, Vec3};
use bevy::prelude::{Commands, Entity};
use hl2_bevy::{beam, hull_fraction, simulation::Simulation, ui_host::Console};
use hl2_simulation::flashlight::{Light, Placer, Trace};
use std::collections::BTreeMap;

/// A beam that moved farther than this in one frame did not fly there.
const JUMP: f32 = 64.;
/// Steps after which the pull-back from a near wall has settled.
const SETTLED: usize = 24;

#[derive(Default)]
struct Shown {
    placer: Placer,
    last: Option<Vec3>,
    entity: Option<Entity>,
}

/// The beams in the world, by their drones.
#[derive(Default)]
pub struct Beams(BTreeMap<String, Shown>);

impl Shown {
    fn place(&mut self, pose: Pose, trace: Trace) -> Light {
        let axis = |v: Vec3| pose.rotation() * v;
        let view = (pose.origin, axis(Vec3::X), axis(Vec3::NEG_Y), axis(Vec3::Z));
        let near = |last: Vec3| last.distance(pose.origin) <= JUMP;
        let steps = match self.last.is_some_and(near) {
            true => 1,
            false => SETTLED,
        };
        self.last = Some(pose.origin);
        // At full power there is no flicker, so its clock does not matter.
        let mut light = self.placer.place(view, trace, (100., 0.));
        for _ in 1..steps {
            light = self.placer.place(view, trace, (100., 0.));
        }
        light
    }
}

impl Beams {
    /// Shows one beam for each of `lit`, from where it is, and takes the others away.
    pub fn show(
        &mut self,
        commands: &mut Commands,
        lit: &BTreeMap<String, Pose>,
        (sim, ui): (&Simulation, &Console),
    ) {
        self.0.retain(|name, shown| {
            let keep = lit.contains_key(name);
            if let Some(entity) = shown.entity.filter(|_| !keep) {
                commands.entity(entity).try_despawn();
            }
            keep
        });
        let trace = |from: Vec3, to: Vec3| hull_fraction(&sim.physics, from, to);
        for (name, pose) in lit {
            let shown = self.0.entry(name.clone()).or_default();
            let light = beam(shown.place(*pose, &trace), Some(ui));
            match shown.entity {
                Some(entity) => drop(commands.entity(entity).try_insert(light)),
                None => shown.entity = Some(commands.spawn(light).id()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beam_sent_to_a_wall_is_pulled_back_at_once_and_one_that_flies_there_eases() {
        // A wall 40 units ahead, open behind.
        let wall = |from: Vec3, to: Vec3| match to.x > 40. && from.x <= 40. {
            true => (40. - from.x) / (to.x - from.x),
            false => 1.,
        };
        let near = |shown: &mut Shown, x: f32| {
            let pose = Pose::new(Vec3::X * x, [0., 0.]);
            shown.place(pose, &wall).near
        };
        let sent = near(&mut Shown::default(), 0.);
        assert!((sent - 92.).abs() < 1., "{sent}");
        let mut flown = Shown::default();
        // From where the wall is out of reach.
        near(&mut flown, -100.);
        let eased = near(&mut flown, -60.);
        assert!(eased < 20., "{eased}");
    }
}
