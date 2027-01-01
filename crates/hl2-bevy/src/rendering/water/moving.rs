//! Water that moves with its entity (`func_water_analog`): drawn at the entity's place, and seen
//! by the reflection and the fog where it is now.
use super::reflection::WaterSurface;
use crate::assets::water::Moving;
use crate::rendering::SourceEntity;
use bevy::prelude::{Changed, Component, Or, Query, Transform, Visibility};
use modkit_core::Liquids;
use std::sync::Arc;

/// The water a moving surface belongs to.
#[derive(Component, Clone, Debug)]
pub(crate) struct WaterBody {
    /// Around the entity's origin.
    volume: Arc<Liquids>,
    bounds: [glam::Vec3; 2],
    top: f32,
    /// Where the entity is; None while it is hidden or gone.
    at: Option<glam::Vec3>,
}

impl WaterBody {
    #[cfg(test)]
    pub(crate) fn around(volume: Arc<Liquids>) -> Self {
        Self {
            volume,
            bounds: [glam::Vec3::ZERO; 2],
            top: 0.,
            at: None,
        }
    }

    /// Whether an eye is in the water.
    pub fn holds(&self, eye: glam::Vec3) -> bool {
        (self.at).is_some_and(|at| self.volume.at(eye - at).is_some())
    }

    /// The height of its surface.
    pub fn top(&self) -> f32 {
        self.top + self.at.map_or(0., |at| at.z)
    }
}

/// What a surface of moving water has besides those of the map.
pub(super) fn components(moving: Moving) -> impl bevy::prelude::Bundle {
    let body = WaterBody {
        volume: moving.volume,
        bounds: moving.bounds,
        top: moving.top,
        at: None,
    };
    (
        SourceEntity(moving.entity),
        Visibility::Inherited,
        crate::visibility::PvsDraw::default(),
        body,
    )
}

type Moved = Or<(Changed<Transform>, Changed<Visibility>)>;

/// Tells the fog and the reflection where each water that moved is now. One that is not shown
/// is out of everybody's sight.
pub(super) fn follow(
    mut waters: Query<(&Transform, &Visibility, &mut WaterBody, &mut WaterSurface), Moved>,
) {
    for (transform, visibility, mut body, mut surface) in &mut waters {
        let at = crate::bevy_to_source(transform.translation);
        body.at = (*visibility != Visibility::Hidden).then_some(at);
        let place = body.at.unwrap_or(glam::Vec3::INFINITY);
        [surface.min, surface.max] = body.bounds.map(|corner| corner + place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::World;
    use glam::Vec3;
    use modkit_core::{Brush, Plane};

    #[test]
    fn the_surface_and_the_volume_follow_the_entity() {
        let sides = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ];
        let brush = Brush {
            contents: 0x20,
            planes: sides
                .map(|normal| Plane {
                    normal,
                    distance: 8.,
                })
                .into(),
        };
        let bounds = [Vec3::new(-8., -8., 8.), Vec3::splat(8.)];
        let mut world = World::new();
        let water = world.spawn((
            Transform::from_translation(crate::source_to_bevy(bevy::math::Vec3::Z * 100.)),
            WaterSurface {
                spec: super::super::tests::sample_spec(true),
                min: bounds[0],
                max: bounds[1],
            },
            components(Moving {
                entity: 0,
                volume: Arc::new(Liquids::new([&brush])),
                bounds,
                top: 8.,
            }),
        ));
        let water = water.id();
        world.run_system_once(follow).unwrap();
        let body = world.get::<WaterBody>(water).unwrap();
        assert!(body.holds(Vec3::Z * 104.) && !body.holds(Vec3::Z * 4.));
        assert_eq!(body.top(), 108.);
        assert_eq!(world.get::<WaterSurface>(water).unwrap().max.z, 108.);
        *world.get_mut::<Visibility>(water).unwrap() = Visibility::Hidden;
        world.run_system_once(follow).unwrap();
        assert!(!world.get::<WaterBody>(water).unwrap().holds(Vec3::Z * 104.));
        let hidden = world.get::<WaterSurface>(water).unwrap();
        assert!(
            hidden.max.z > 1e9 && hidden.min.x > 1e9,
            "nobody is over or under it"
        );
    }
}
