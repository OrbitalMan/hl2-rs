//! Which way a shadow falls on a map that has two (`ShadowControl::sun`): along the sun's light where
//! that reaches the caster, else the map's one way. A caster that the sun has reached has a second one
//! of its own, its twin, for the shadow along the light; as it comes into the light or leaves it the one
//! goes out while the other comes in, and neither turns. Once a fade is over only one of them is there.
use super::caster::{Caster, Drawn};
use glam::Vec3;
use hl2_simulation::{physics::Physics, shadows::ShadowControl};
use modkit_core::lighting::LightingData;

/// A caster is asked about again once it moved this far.
const ASK: f32 = 8.;
const FADE_SECONDS: f32 = 1.;

/// What a caster knows of the sun.
#[derive(Default)]
pub(super) struct Sun {
    /// Where its middle was when it was last asked, and the answer.
    asked: Option<(Vec3, bool)>,
    /// Its twin among the casters.
    twin: Option<usize>,
}

impl Sun {
    /// The next answer is a new one.
    pub(super) fn forget(&mut self) {
        self.asked = None;
    }

    fn reaches(&mut self, middle: Vec3, ask: impl FnOnce() -> bool) -> bool {
        match self.asked {
            Some((at, lit)) if at.distance_squared(middle) < ASK * ASK => lit,
            _ => {
                let lit = ask();
                self.asked = Some((middle, lit));
                lit
            }
        }
    }
}

/// Whether light along `way` comes to a point: from the sky that the map was compiled with, and past
/// the brushes that were added since.
fn reaches(way: Vec3, p: Vec3, (lighting, physics): (Option<&LightingData>, &Physics)) -> bool {
    let sky = lighting.and_then(|lighting| lighting.sky_distance(p, -way));
    // Not the sky's own brush.
    let past = |far: f32| physics.brush_occluder(p, p - way * (far - 1.));
    sky.is_some_and(|far| past(far).is_none())
}

/// How much of a shadow is there after a frame of `seconds`.
fn faded(share: f32, comes: bool, seconds: f32) -> f32 {
    let step = seconds / FADE_SECONDS;
    match comes {
        true => (share + step).min(1.),
        false => (share - step).max(0.),
    }
}

/// Shares a caster's shadow out between it and its twin; `seconds`: since the last frame. One that was
/// not there then has the shadow of its place at once. Without a second way it costs nothing.
pub(super) fn share_out(
    casters: &mut Vec<Caster>,
    index: usize,
    drawn: Drawn,
    (control, seconds): (&ShadowControl, f32),
) {
    let twin = casters[index].sun.twin;
    if control.sun.is_none() && twin.is_none() {
        return;
    }
    let (game, sim, _) = drawn;
    let lit = control.sun.is_some_and(|way| {
        let caster = &mut casters[index];
        let by = (game.world.lighting.as_deref(), &sim.physics);
        caster
            .middle(drawn)
            .is_some_and(|middle| caster.sun.reaches(middle, || reaches(way, middle, by)))
    });
    if !lit && twin.is_none() {
        return;
    }
    let twin = twin.unwrap_or_else(|| {
        let twin = casters[index].twin();
        casters.push(twin);
        casters.len() - 1
    });
    let was = casters[index].shown || casters[twin].shown;
    let share = match was && control.sun.is_some() {
        true => faded(casters[twin].share, lit, seconds),
        false => f32::from(lit),
    };
    casters[index].sun.twin = Some(twin);
    casters[index].share = 1. - share;
    casters[twin].share = share;
    casters[index].goes = lit;
    casters[twin].goes = !lit;
}

#[cfg(test)]
mod tests {
    use super::super::{Mode, place};
    use super::*;
    use crate::{gameplay::Gameplay, simulation::Simulation};
    use glam::Vec2;
    use hl2_simulation::shadows::receivers::Decal;
    use modkit_core::animation::Rig;
    use modkit_core::lighting::{LightLeaf, LightNode};
    use modkit_core::{Brush, Entity, Plane, World};
    use std::sync::Arc;

    const STEEP: Vec3 = Vec3::NEG_Z;
    const SUN: Vec3 = Vec3::X;
    const SHADE: f32 = 50.;
    const LIGHT: f32 = -20.;

    /// A space with sky on one side, which light comes through where `y` is below 0, and a crate in
    /// it. Where `y` is below -60 a brush that only physics knows stands before the sky.
    fn world() -> World {
        let leaf = |contents, sky_faces| LightLeaf {
            contents,
            flags: 0,
            mins: Vec3::splat(-1000.),
            maxs: Vec3::splat(1000.),
            ambient_count: 0,
            ambient_first: 0,
            sky_faces,
            brushes: Vec::new(),
        };
        let sky = [[-500., -500.], [0., -500.], [0., 500.], [-500., 500.]];
        let sky = sky.map(|[y, z]| Vec3::new(0., y, z)).to_vec();
        let lighting = LightingData {
            nodes: vec![LightNode {
                normal: Vec3::X,
                distance: 0.,
                children: [-1, -2],
            }],
            leaves: vec![leaf(0, vec![sky]), leaf(1, Vec::new())],
            ..LightingData::default()
        };
        let plane = |normal: Vec3, distance| Plane { normal, distance };
        let brush = Brush {
            contents: 1,
            planes: vec![
                plane(Vec3::X, 30.),
                plane(Vec3::NEG_X, -20.),
                plane(Vec3::Y, -60.),
                plane(Vec3::NEG_Y, 200.),
                plane(Vec3::Z, 100.),
                plane(Vec3::NEG_Z, 100.),
            ],
        };
        let keys = [("classname", "prop_physics"), ("model", "a.mdl")];
        let mut world = World {
            entities: vec![Entity {
                properties: keys.map(|(k, v)| (k.to_owned(), v.to_owned())).to_vec(),
            }],
            lighting: Some(Arc::new(lighting)),
            brushes: vec![brush],
            ..World::default()
        };
        let rig = Rig {
            view_bounds: (Vec3::splat(-8.), Vec3::splat(8.)),
            ..Rig::default()
        };
        world.rigs.insert("a.mdl#0".into(), rig);
        world
    }

    /// The game with that crate and its shadows.
    struct Seen {
        game: Gameplay,
        sim: Simulation,
        casters: Vec<Caster>,
        control: ShadowControl,
    }

    impl Seen {
        fn new(sun: Option<Vec3>) -> Self {
            let game = Gameplay::synthetic(world());
            let sim = Simulation::new(&game.world, Vec3::ZERO, 0., 0., false, vec![]);
            let caster = Caster::of(&game.world, 0, ("a.mdl#0".into(), 1.)).unwrap();
            Self {
                control: ShadowControl {
                    direction: STEEP,
                    sun,
                    ..ShadowControl::from_world(&game.world)
                },
                game,
                sim,
                casters: vec![caster],
            }
        }

        /// A frame of `seconds` with the crate at `y`: the share of each shadow that is drawn, the
        /// steep one first.
        fn frame(&mut self, mode: Mode, y: f32, seconds: f32) -> Vec<f32> {
            self.game.scene.states[0].visible = true;
            self.game.scene.states[0].origin = Vec3::new(100., y, 0.);
            let drawn = (&self.game, &self.sim, None);
            let by = (&self.control, mode, None);
            let shown = place(&mut self.casters, drawn, by, (&[], seconds));
            assert_eq!(shown.len(), self.casters.len());
            let each = self.casters.iter_mut().zip(shown);
            let share = |(caster, shown): (&mut Caster, bool)| {
                caster.show(shown);
                if shown {
                    assert_eq!(caster.at.origin.y, y, "it follows the crate");
                }
                f32::from(shown) * caster.share
            };
            each.map(share).collect()
        }
    }

    #[test]
    fn the_shadow_along_the_sun_comes_in_while_the_other_goes_and_turns_back_from_where_it_is() {
        let mut seen = Seen::new(Some(SUN));
        assert_eq!(seen.frame(Mode::Texture, SHADE, 0.1), [1.]);
        assert_eq!(seen.frame(Mode::Texture, LIGHT, 0.25), [0.75, 0.25]);
        assert_eq!(seen.frame(Mode::Texture, LIGHT - 1., 0.25), [0.5, 0.5]);
        assert!(seen.casters[0].goes && !seen.casters[1].goes);
        assert_eq!(seen.frame(Mode::Texture, SHADE, 0.125), [0.625, 0.375]);
        assert!(!seen.casters[0].goes && seen.casters[1].goes);
        assert_eq!(seen.frame(Mode::Texture, LIGHT, 0.625), [0., 1.]);
        assert_eq!(seen.frame(Mode::Texture, SHADE, 2.), [1., 0.]);
        let ways = seen.casters.iter().map(|c| seen.control.cast(c.sunlit).0);
        let ways: Vec<Vec3> = ways.collect();
        assert!(ways[0] == STEEP && ways[1].x > 0.9, "{ways:?}");
    }

    #[test]
    fn at_first_sight_it_is_there_at_once() {
        let mut seen = Seen::new(Some(SUN));
        assert_eq!(seen.frame(Mode::Texture, LIGHT, 0.1), [0., 1.]);
        // Nor is there a fade that nobody saw.
        seen.frame(Mode::Off, LIGHT, 0.1);
        assert_eq!(seen.frame(Mode::Texture, SHADE, 0.1), [1., 0.]);
    }

    #[test]
    fn it_asks_again_only_after_some_units_or_when_the_map_is_another() {
        let mut seen = Seen::new(Some(SUN));
        seen.frame(Mode::Texture, 1., 0.1);
        assert_eq!(seen.frame(Mode::Texture, -6., 1.), [1.]);
        assert_eq!(seen.frame(Mode::Texture, -8., 1.), [0., 1.]);
        assert_eq!(seen.frame(Mode::Texture, -1., 1.), [0., 1.]);
        assert_eq!(seen.frame(Mode::Texture, 2., 1.), [1., 0.]);
        assert_eq!(seen.frame(Mode::Texture, -1., 1.), [1., 0.]);
        seen.casters.iter_mut().for_each(Caster::invalidate);
        assert_eq!(seen.frame(Mode::Texture, -1., 1.), [0., 1.]);
    }

    #[test]
    fn a_brush_that_the_compiled_map_does_not_know_keeps_the_light_out() {
        let mut seen = Seen::new(Some(SUN));
        assert_eq!(seen.frame(Mode::Texture, -100., 0.1), [1.]);
        assert_eq!(seen.frame(Mode::Texture, -40., 1.), [0., 1.]);
    }

    #[test]
    fn a_map_with_one_way_and_low_detail_ask_nothing() {
        for (sun, mode) in [(None, Mode::Texture), (Some(SUN), Mode::Blob)] {
            let mut seen = Seen::new(sun);
            assert_eq!(seen.frame(mode, LIGHT, 0.1), [1.]);
            assert!(seen.casters[0].sun.asked.is_none());
        }
        // The one along the sun goes at once with a switch to either.
        let mut seen = Seen::new(Some(SUN));
        seen.frame(Mode::Texture, LIGHT, 0.1);
        assert_eq!(seen.frame(Mode::Blob, LIGHT, 0.1), [1., 0.]);
        assert_eq!(seen.frame(Mode::Texture, LIGHT, 1.), [0., 1.]);
        seen.control.sun = None;
        assert_eq!(seen.frame(Mode::Texture, LIGHT, 0.1), [1., 0.]);
    }

    #[test]
    fn a_shadow_is_drawn_again_when_its_share_changes() {
        let whole = (Vec2::ZERO, Vec2::ONE);
        let mut caster = Caster::synthetic(true, true, whole, Decal::default());
        assert!(!caster.show(true));
        caster.share = 0.5;
        assert!(caster.show(true) && !caster.show(true));
        assert!(caster.show(false));
    }
}
