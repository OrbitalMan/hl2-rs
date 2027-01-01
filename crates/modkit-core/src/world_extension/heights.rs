//! The light of a tall fixed model by its height: levels of its own for each part of the light, put
//! together for the lamps that are on.
use super::{ModelAmbient, VerticalLight};
use glam::Vec3;

/// How much of a part of a model's light there is at each of the heights, of its strongest.
pub type Levels = [f32; 12];

/// A part of the light at twelve heights as one cube, that of its strongest height, and its
/// levels. Light that may be less than nothing, as with a door open, has levels of either sign.
/// Nothing at any height: a black cube with full levels, so that what is added to it later shows.
pub fn levelled(heights: &[[Vec3; 6]; 12]) -> ([Vec3; 6], Levels) {
    let strongest = heights
        .iter()
        .max_by(|a, b| sum(a).abs().total_cmp(&sum(b).abs()));
    let cube = strongest.copied().unwrap_or_default();
    let most = sum(&cube);
    if most == 0. {
        return (cube, [1.; 12]);
    }
    (cube, heights.each_ref().map(|own| sum(own) / most))
}

fn sum(cube: &[Vec3; 6]) -> f32 {
    cube.iter().sum::<Vec3>().element_sum()
}

impl ModelAmbient {
    /// The cube and the light by height with the styles at these values.
    pub fn lit(&self, value: impl Fn(u16) -> f32) -> ([Vec3; 6], Option<VerticalLight>) {
        let Some(profile) = self.profile.filter(|_| !self.levels.is_empty()) else {
            return (self.shown(value), self.profile);
        };
        let plain = (&self.cube, &profile.levels, 1.);
        let styles = self.styles.iter().zip(&self.levels);
        let styles = styles.map(|((style, cube), levels)| (cube, levels, value(*style)));
        let mut heights = [[Vec3::ZERO; 6]; 12];
        for (cube, levels, value) in std::iter::once(plain).chain(styles) {
            for (sum, level) in heights.iter_mut().zip(levels) {
                let sides = sum.iter_mut().zip(cube);
                sides.for_each(|(sum, light)| *sum += *light * (level * value));
            }
        }
        let heights = heights.map(|cube| cube.map(|light| light.max(Vec3::ZERO)));
        let strength = heights.each_ref().map(sum);
        let (most, all) = (
            strength.iter().copied().fold(0., f32::max),
            strength.iter().sum::<f32>(),
        );
        if most <= 0. {
            return ([Vec3::ZERO; 6], Some(profile));
        }
        // One cube stands for all heights: their mean, as bright as the brightest.
        let side = |k: usize| heights.iter().map(|cube| cube[k]).sum::<Vec3>() * (most / all);
        let levels = strength.map(|own| own / most);
        (
            std::array::from_fn(side),
            Some(VerticalLight { levels, ..profile }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATTIC: u16 = 64;
    const CORRIDOR: u16 = 67;

    /// A ladder through a hatch: the lamp above reaches its four highest places, the lamp below
    /// the other eight, each from a side of its own.
    fn ladder() -> ModelAmbient {
        let from = |reached: std::ops::Range<usize>, side: usize| {
            let mut heights = [[Vec3::ZERO; 6]; 12];
            heights[reached]
                .iter_mut()
                .for_each(|cube| cube[side] = Vec3::splat(0.4));
            levelled(&heights)
        };
        let ((above, high), (below, low)) = (from(8..12, 4), from(0..8, 0));
        ModelAmbient {
            profile: Some(VerticalLight {
                base: 0.,
                step: 10.,
                levels: [1.; 12],
            }),
            styles: vec![(ATTIC, above), (CORRIDOR, below)],
            levels: vec![high, low],
            ..Default::default()
        }
    }

    /// The light at a height, over all sides.
    fn at(model: &ModelAmbient, height: usize, on: &[u16]) -> f32 {
        let (cube, profile) = model.lit(|style| f32::from(u8::from(on.contains(&style))));
        cube.iter().map(|side| side.x).sum::<f32>() * profile.unwrap().levels[height]
    }

    #[test]
    fn each_lamp_lights_the_heights_it_reaches_whichever_are_on() {
        let model = ladder();
        for (on, low, high) in [
            (&[ATTIC][..], 0., 0.4),
            (&[CORRIDOR], 0.4, 0.),
            (&[ATTIC, CORRIDOR], 0.4, 0.4),
            (&[], 0., 0.),
        ] {
            let light = [at(&model, 2, on), at(&model, 10, on)];
            assert!(
                (light[0] - low).abs() < 1e-5 && (light[1] - high).abs() < 1e-5,
                "{on:?}: {light:?}"
            );
        }
    }

    #[test]
    fn light_that_an_open_door_takes_away_is_taken_at_its_heights() {
        let mut model = ladder();
        model.cube = [Vec3::splat(0.1); 6];
        let mut less = [[Vec3::ZERO; 6]; 12];
        less[3] = [Vec3::splat(-0.1); 6];
        less[4] = [Vec3::splat(0.05); 6];
        let (cube, levels) = levelled(&less);
        assert_eq!((levels[3], levels[4], levels[5]), (1., -0.5, 0.));
        (model.styles, model.levels) = (vec![(9, cube)], vec![levels]);
        assert!(at(&model, 3, &[9]).abs() < 1e-6);
        assert!((at(&model, 4, &[9]) - 0.9).abs() < 1e-5);
        assert!((at(&model, 5, &[9]) - 0.6).abs() < 1e-5);
    }
}
