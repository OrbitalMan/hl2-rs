//! What has been sounding in the world, for whoever asks: each sound as it starts, with its
//! script name, wave, place and source. Menu sounds are left out. Kept only while somebody
//! wants it; else no system of this runs and nothing is stored.
use super::voices;
use bevy::ecs::query::Added;
use bevy::prelude::{
    App, Entity, IntoScheduleConfigs, Last, Query, RemovedComponents, Res, Resource,
};
use glam::Vec3;
use hl2_bevy::{Audio, SoundPlayer, gameplay::Gameplay};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Sounds kept; the oldest go first.
const KEPT: usize = 256;

#[derive(Clone, Debug)]
pub struct Heard {
    /// Counts up from the first one kept.
    pub number: u64,
    /// Scene time of its start; for one that was already playing when the log began, of that.
    pub time: f64,
    /// Its sound script, or the wave itself.
    pub name: String,
    pub wave: String,
    pub entity: Option<usize>,
    /// The game did not say whose it is: `entity` is the NPC it came from by its place.
    pub likely: bool,
    /// A drone said it.
    pub of_drone: bool,
    /// Where it started; `None` for one without a place, which is at the listener's ears.
    pub origin: Option<Vec3>,
    /// Decibels as the sound scripts count them; 0 is heard everywhere alike.
    pub soundlevel: f32,
    /// How long its wave is, where that is known.
    pub seconds: Option<f32>,
    /// Whether it still sounds.
    pub playing: bool,
    player: Entity,
}

/// The log; its clones are the same one.
#[derive(Resource, Clone, Default)]
pub struct SoundLog(Arc<Mutex<Kept>>);

impl SoundLog {
    pub fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Starts the log with what sounds now, or ends and empties it.
    pub fn keep(&self, wanted: bool) {
        let mut kept = self.kept();
        if kept.wanted != wanted {
            *kept = Kept {
                wanted,
                next: kept.next,
                ..Default::default()
            };
        }
    }
}

#[derive(Default)]
pub struct Kept {
    wanted: bool,
    begun: bool,
    next: u64,
    /// Scene time of the last look.
    time: f64,
    heard: VecDeque<Heard>,
}

impl Kept {
    /// Whether it holds what sounds now; just after `keep(true)` it does not yet.
    pub fn ready(&self) -> bool {
        self.begun
    }
    /// The number the next sound gets.
    pub fn next(&self) -> u64 {
        self.next
    }
    /// The sounds kept, oldest first.
    pub fn heard(&self) -> impl DoubleEndedIterator<Item = &Heard> {
        self.heard.iter()
    }

    fn add(&mut self, (entity, player): (Entity, &SoundPlayer), audio: &Audio, game: &Gameplay) {
        if player.of_ui() {
            return;
        }
        if self.heard.len() == KEPT {
            self.heard.pop_front();
        }
        let source = player.entity();
        let anonymous = source.is_none() && player.emitter().is_none();
        let likely = (player.origin().filter(|_| anonymous)).and_then(|at| nearest(game, at));
        self.heard.push_back(Heard {
            number: self.next,
            time: self.time,
            name: player.name().to_owned(),
            wave: player.wave().to_owned(),
            entity: source.or(likely),
            likely: likely.is_some(),
            of_drone: player.emitter().is_some_and(voices::is_ours),
            origin: player.origin(),
            soundlevel: player.soundlevel(),
            seconds: audio.seconds(player.wave()),
            playing: true,
            player: entity,
        });
        self.next += 1;
    }
}

pub fn install(app: &mut App) {
    let wanted = |log: Res<SoundLog>| log.kept().wanted;
    app.init_resource::<SoundLog>()
        .add_systems(Last, update.run_if(wanted).before(hl2_bevy::observe_sounds));
}

/// An NPC's sound starts at its body: feet, middle or eyes.
const BODY: f32 = 96.;

fn nearest(game: &Gameplay, at: Vec3) -> Option<usize> {
    let away = |id: &usize| Some((*id, game.scene.states.get(*id)?.origin.distance(at)));
    let near = (game.ai.actors.keys().filter_map(away)).filter(|(_, away)| *away < BODY);
    near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
}

type Started<'w, 's> = Query<'w, 's, (Entity, &'static SoundPlayer), Added<SoundPlayer>>;

pub(super) fn update(
    log: Res<SoundLog>,
    (audio, game): (Option<Res<Audio>>, Res<Gameplay>),
    (all, started): (Query<(Entity, &SoundPlayer)>, Started),
    mut ended: RemovedComponents<SoundPlayer>,
) {
    let Some(audio) = audio else {
        return;
    };
    let log = &mut *log.kept();
    // Another map, or an earlier save: what was heard has not been.
    if game.scene.time < log.time {
        log.heard.clear();
        log.begun = false;
    }
    log.time = game.scene.time;
    let gone: Vec<Entity> = ended.read().collect();
    for heard in log.heard.iter_mut().filter(|heard| heard.playing) {
        heard.playing = !gone.contains(&heard.player);
    }
    if log.begun {
        for sound in &started {
            log.add(sound, &audio, &game);
        }
    } else {
        log.begun = true;
        for sound in &all {
            log.add(sound, &audio, &game);
        }
    }
}
