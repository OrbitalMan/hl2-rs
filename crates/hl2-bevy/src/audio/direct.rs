//! The sounds of the world for code beside the simulation: reading what plays, and playing an
//! installed sound from any point without telling the simulation.
use super::late::{PreparedLateAudio, already_loaded, prepare_npc_audio};
use super::{Audio, SoundPlayer};
use crate::{gameplay::Gameplay, simulation::Simulation};
use bevy::prelude::Commands;
use glam::Vec3;
use hl2_simulation::sounds::SoundRequest;
use source_assets::vpk::Vfs;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The level of a plain voice (`SNDLVL_NORM`).
const PLAIN_LEVEL: f32 = 75.;

/// What a sound was asked for as, and by which entity.
pub(super) struct Cue {
    name: String,
    entity: Option<usize>,
}

impl Cue {
    pub fn of(request: &SoundRequest, ambient: Option<usize>) -> Self {
        // Other emitter spaces start far above the entities.
        let emitter = request.emitter.filter(|id| *id < 1 << 40);
        let actor = request.actor.as_ref().and_then(|a| a.entity);
        Self {
            name: request.name.clone(),
            entity: actor.or(ambient).or(emitter.map(|id| id as usize)),
        }
    }
}

impl SoundPlayer {
    /// Its sound script, or the wave itself.
    pub fn name(&self) -> &str {
        &self.cue.name
    }
    pub fn wave(&self) -> &str {
        &self.path
    }
    pub fn entity(&self) -> Option<usize> {
        self.cue.entity
    }
    pub fn emitter(&self) -> Option<u64> {
        self.emitter.as_ref().map(|(emitter, _)| *emitter)
    }
    /// Where it started; `None` for one without a place.
    pub fn origin(&self) -> Option<Vec3> {
        self.spatial.map(|(origin, _)| origin)
    }
    /// Moves one that has a place.
    pub fn place(&mut self, to: Vec3) {
        if let Some((origin, _)) = &mut self.spatial {
            *origin = to;
        }
    }
    /// Decibels as the sound scripts count them; 0 is heard everywhere alike.
    pub fn soundlevel(&self) -> f32 {
        self.soundlevel
    }
    /// A menu's sound.
    pub fn of_ui(&self) -> bool {
        self.ui
    }
}

impl Audio {
    /// The installed sound scripts' names, in lower case.
    pub fn sound_names(&self) -> impl Iterator<Item = &str> {
        self.library.names()
    }
    /// How long a wave in memory is.
    pub fn seconds(&self, wave: &str) -> Option<f32> {
        let summary = self.library.decoded.get(wave);
        summary.map(|summary| summary.seconds() as f32)
    }
    /// The waves of a sound script or wave that are not in memory, or why there is no such
    /// sound. Sentences are none.
    pub fn missing_waves(&self, sound: &str) -> Result<Vec<String>, String> {
        let mut waves = (self.library.all_alternatives(sound)).map_err(|e| format!("{e:#}"))?;
        waves.retain(|wave| {
            let distance = self.library.distance_variant(wave);
            !already_loaded(&|key| self.waves.contains_key(key), wave, distance)
        });
        Ok(waves)
    }
    /// The work of reading what `sounds` need, for a worker; its result goes to [`Self::add`].
    pub fn reader(
        &self,
        vfs: Arc<Vfs>,
        sounds: BTreeSet<String>,
    ) -> impl FnOnce() -> PreparedLateAudio + Send + 'static {
        let loaded = self.loaded_wave_paths();
        move || prepare_npc_audio(&vfs, &Default::default(), &loaded, &sounds)
    }
    pub fn add(&mut self, late: PreparedLateAudio, game: &mut Gameplay) {
        self.merge_late(late, &mut game.scene.lipsync);
    }
    /// Plays a sound that has a place and whose waves are in memory; the wave chosen. It is
    /// heard and captioned as any other, but no microphone of the map passes it on.
    pub fn play_at(
        &mut self,
        commands: &mut Commands,
        request: &SoundRequest,
        sim: &Simulation,
        game: &mut Gameplay,
    ) -> Option<String> {
        let (volume, pitch, level) = self.library.draw_params(&request.name);
        // It has a place, also where the script means to be heard everywhere.
        let level = if level > 0. { level } else { PLAIN_LEVEL };
        let place = (volume, pitch, Some((request.origin?, level)));
        let playback = (!sim.world_running(), None, None);
        let wave = self.emit(commands, request, false, place, playback)?;
        let player = Vec3::from_array(sim.eye().to_array());
        let caption = self.caption(request, &wave, None, (request.origin, player));
        game.caption_messages.extend(caption);
        Some(wave)
    }
}

#[cfg(test)]
mod tests {
    use super::super::late::tests::test_audio;
    use super::super::playback::MixParams;
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::{App, Res, ResMut};

    #[test]
    fn a_sound_played_beside_the_simulation_is_not_told_to_it() {
        let world = modkit_core::World::default();
        let mut audio = test_audio();
        let mut game = Gameplay::synthetic(world.clone());
        assert!(audio.missing_waves("No.Such").is_err());
        assert_eq!(audio.missing_waves("a.wav").unwrap(), ["a.wav"]);
        let pcm = super::super::wav_bytes(&[0.25; 64], 1).unwrap().into();
        let late = PreparedLateAudio {
            waves: vec![("a.wav".into(), pcm)],
            ..Default::default()
        };
        audio.add(late, &mut game);
        assert!(audio.missing_waves("a.wav").unwrap().is_empty());
        let mut app = App::new();
        app.insert_resource(Simulation::new(&world, Vec3::ZERO, 0., 0., false, vec![]))
            .insert_resource(audio)
            .insert_resource(game);
        let play = |mut commands: Commands,
                    mut audio: ResMut<Audio>,
                    sim: Res<Simulation>,
                    mut game: ResMut<Gameplay>| {
            let request = SoundRequest {
                origin: Some(Vec3::X),
                emitter: Some(7 << 40),
                ..SoundRequest::from("a.wav")
            };
            audio.play_at(&mut commands, &request, &sim, &mut game)
        };
        let wave = app.world_mut().run_system_once(play).unwrap();
        assert_eq!(wave.as_deref(), Some("a.wav"));
        let mut players = app.world_mut().query::<&mut SoundPlayer>();
        let mut player = players.single_mut(app.world_mut()).unwrap();
        assert_eq!((player.name(), player.wave()), ("a.wav", "a.wav"));
        assert_eq!((player.entity(), player.emitter()), (None, Some(7 << 40)));
        player.place(Vec3::Y);
        assert_eq!(player.origin(), Some(Vec3::Y));
        // Loud beside it, quieter farther off, and as loud again where it is taken along.
        let mut heard = |place: Vec3, listener: Vec3| {
            let mut players = app.world_mut().query::<&mut SoundPlayer>();
            let mut player = players.single_mut(app.world_mut()).unwrap();
            player.place(place);
            let params = MixParams {
                spatial: player.spatial,
                music: false,
                ui: false,
                path: "a.wav",
                mix_class: "",
                channel: 2,
                soundlevel: player.soundlevel,
            };
            let mut audio = app.world_mut().resource_mut::<Audio>();
            let ([left, right], ..) = audio.voice_gains(1., listener, &params);
            left.max(right)
        };
        let far = Vec3::X * 2000.;
        let (near, away) = (heard(Vec3::ZERO, Vec3::X), heard(Vec3::ZERO, far));
        assert!(near > 0. && away < near / 4., "{near} {away}");
        assert_eq!(heard(far + Vec3::NEG_X, far), near);
        let game = app.world().resource::<Gameplay>();
        assert!(game.sound_requests.is_empty() && game.ai.sounds.sounds.is_empty());
    }
}
