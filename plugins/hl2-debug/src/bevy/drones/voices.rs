//! What drones say: installed sounds, one after another, from where the body is. No entity makes
//! them, so no NPC hears them and nothing of the map reacts. Waves that the map did not load are
//! read on a worker.
use super::Vec3;
use bevy::prelude::{Commands, Entity, Query, Res, ResMut};
use hl2_bevy::runtime_props::RuntimeProps;
use hl2_bevy::{Audio, LateAudio, SoundPlayer, gameplay::Gameplay, simulation::Simulation};
use hl2_simulation::sounds::{SoundRequest, raw_wave};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

/// The emitter ids of these sounds, apart from those of entities, projectiles and weapons.
const EMITTERS: u64 = 6 << 40;
/// The channel of speech (`CHAN_VOICE`).
const CHANNEL: i32 = 2;

/// Whether a drone made the sound of this emitter.
pub fn is_ours(emitter: u64) -> bool {
    emitter >> 40 == EMITTERS >> 40
}

/// What became of one sound of a line.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Started { wave: String, seconds: Option<f32> },
    Failed(String),
}

struct Line {
    emitter: u64,
    origin: Vec3,
    /// Sounds still to come.
    sounds: VecDeque<String>,
    /// Whether its waves were already sent for.
    fetched: bool,
}

/// What a line does next.
#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Fetch,
    Start,
    Fail(String),
}

impl Line {
    /// `missing` tells the waves of its next sound that are not in memory.
    fn step(&self, loading: bool, missing: &dyn Fn(&str) -> Result<Vec<String>, String>) -> Step {
        let Some(sound) = self.sounds.front() else {
            return Step::Wait;
        };
        match missing(sound) {
            Err(error) => Step::Fail(error),
            Ok(waves) if waves.is_empty() => Step::Start,
            Ok(_) if loading => Step::Wait,
            Ok(_) if !self.fetched => Step::Fetch,
            Ok(waves) => Step::Fail(format!("{} not found in installed game", waves.join(", "))),
        }
    }
}

type Slot = Arc<Mutex<Option<LateAudio>>>;

#[derive(Default)]
pub struct Voices {
    lines: BTreeMap<String, Line>,
    begun: u64,
    /// Emitters to silence.
    cut: Vec<u64>,
    loading: Option<Slot>,
}

/// The game a voice is heard in.
pub struct Stage<'a, 'w, 's> {
    pub commands: &'a mut Commands<'w, 's>,
    pub audio: &'a mut ResMut<'w, Audio>,
    pub props: Option<&'a Res<'w, RuntimeProps>>,
    pub game: &'a mut ResMut<'w, Gameplay>,
    pub sim: &'a Simulation,
}

impl Voices {
    /// Says `sounds` in place of what `name` was saying.
    pub fn say(&mut self, name: &str, sounds: Vec<String>, origin: Vec3) {
        self.stop(name);
        self.begun += 1;
        let line = Line {
            emitter: EMITTERS | self.begun,
            origin,
            sounds: sounds.into(),
            fetched: false,
        };
        self.lines.insert(name.to_owned(), line);
    }

    pub fn stop(&mut self, name: &str) {
        let line = self.lines.remove(name);
        self.cut.extend(line.map(|line| line.emitter));
    }

    /// Whether `name` has an active or queued voice line.
    pub fn active(&self, name: &str) -> bool {
        self.lines.contains_key(name)
    }

    /// Whether `name` has something to say that has not started yet.
    pub fn waiting(&self, name: &str) -> bool {
        self.lines.get(name).is_some_and(|l| !l.sounds.is_empty())
    }

    pub fn idle(&self) -> bool {
        self.lines.is_empty() && self.cut.is_empty() && self.loading.is_none()
    }

    /// Moves the voices to where `place` says their drones are, ends those without one, and
    /// starts what comes next. Returns whose sound it was, which, and how it went.
    pub fn step(
        &mut self,
        stage: &mut Stage,
        players: &mut Query<(Entity, &mut SoundPlayer)>,
        place: &dyn Fn(&str) -> Option<Vec3>,
    ) -> Vec<(String, String, Told)> {
        let gone = self.lines.keys().filter(|name| place(name).is_none());
        for name in gone.cloned().collect::<Vec<_>>() {
            self.stop(&name);
        }
        for (name, line) in &mut self.lines {
            line.origin = place(name).unwrap_or(line.origin);
        }
        self.receive(stage);
        let mut speaking = self.speaking(stage.commands, players);
        let mut told = Vec::new();
        let mut wanted = BTreeSet::new();
        for (name, line) in &mut self.lines {
            if speaking.contains(&line.emitter) {
                continue;
            }
            let loading = self.loading.is_some() || !wanted.is_empty();
            let how = match line.step(loading, &|sound| stage.audio.missing_waves(sound)) {
                Step::Wait => continue,
                Step::Fetch => {
                    line.fetched = true;
                    wanted.extend(line.sounds.iter().cloned());
                    continue;
                }
                Step::Start => start(line, stage),
                Step::Fail(error) => match start(line, stage) {
                    started @ Told::Started { .. } => started,
                    Told::Failed(_) => Told::Failed(error),
                },
            };
            if matches!(how, Told::Started { .. }) {
                speaking.insert(line.emitter);
            }
            let sound = line.sounds.pop_front().unwrap_or_default();
            told.push((name.clone(), sound, how));
        }
        let unsaid = |line: &Line| !line.sounds.is_empty() || speaking.contains(&line.emitter);
        self.lines.retain(|_, line| unsaid(line));
        if !wanted.is_empty() {
            self.fetch(stage, wanted);
        }
        told
    }

    /// The emitters that sound now, moved along; those cut end.
    fn speaking(
        &mut self,
        commands: &mut Commands,
        players: &mut Query<(Entity, &mut SoundPlayer)>,
    ) -> BTreeSet<u64> {
        let mut speaking = BTreeSet::new();
        for (entity, mut player) in players {
            let Some(emitter) = player.emitter().filter(|id| is_ours(*id)) else {
                continue;
            };
            if self.cut.contains(&emitter) {
                commands.entity(entity).try_despawn();
            } else if let Some(line) = self.lines.values().find(|l| l.emitter == emitter) {
                speaking.insert(emitter);
                player.place(line.origin);
            }
        }
        self.cut.clear();
        speaking
    }

    fn receive(&mut self, stage: &mut Stage) {
        let ready = self.loading.as_ref().and_then(|slot| {
            // A worker that ended without a result is not waited for.
            let over = Arc::strong_count(slot) == 1;
            let ready = slot.lock().ok().and_then(|mut slot| slot.take());
            ready.or_else(|| over.then(LateAudio::default))
        });
        if let Some(ready) = ready {
            self.loading = None;
            stage.audio.add(ready, stage.game);
        }
    }

    fn fetch(&mut self, stage: &Stage, sounds: BTreeSet<String>) {
        let Some(props) = stage.props else {
            return;
        };
        let slot = Slot::default();
        let (done, read) = (
            slot.clone(),
            stage.audio.reader(props.vfs().clone(), sounds),
        );
        let work = move || {
            let ready = read();
            if let Ok(mut done) = done.lock() {
                *done = Some(ready);
            }
        };
        match hl2_bevy::priority::spawn_background("hl2-drone-voice", work) {
            Ok(_) => self.loading = Some(slot),
            Err(error) => bevy::log::warn!("drone voice thread: {error}"),
        }
    }
}

fn start(line: &Line, stage: &mut Stage) -> Told {
    let sound = line.sounds.front().map_or("", String::as_str);
    let request = SoundRequest {
        channel: Some(CHANNEL),
        origin: Some(line.origin),
        emitter: Some(line.emitter),
        caption: !raw_wave(sound),
        ..sound.into()
    };
    let Stage {
        commands,
        audio,
        game,
        sim,
        ..
    } = stage;
    match audio.play_at(commands, &request, sim, game) {
        Some(wave) => Told::Started {
            seconds: audio.seconds(&wave),
            wave,
        },
        None => Told::Failed("it could not be played".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_waits_for_its_waves_once_and_then_goes_on_without_them() {
        let mut line = Line {
            emitter: EMITTERS,
            origin: Vec3::ZERO,
            sounds: ["here", "away", "wrong"].map(str::to_owned).into(),
            fetched: false,
        };
        let missing = |sound: &str| match sound {
            "here" => Ok(vec![]),
            "away" => Ok(vec!["away.wav".to_owned()]),
            _ => Err("no such sound".to_owned()),
        };
        assert_eq!(line.step(true, &missing), Step::Start);
        line.sounds.pop_front();
        assert_eq!(line.step(true, &missing), Step::Wait);
        assert_eq!(line.step(false, &missing), Step::Fetch);
        line.fetched = true;
        assert!(matches!(line.step(false, &missing), Step::Fail(why) if why.contains("away.wav")));
        line.sounds.pop_front();
        assert!(matches!(line.step(true, &missing), Step::Fail(_)));
        line.sounds.pop_front();
        assert_eq!(line.step(false, &missing), Step::Wait);
    }

    #[test]
    fn a_new_line_cuts_the_old_one() {
        let mut voices = Voices::default();
        voices.say("claude", vec!["a".into()], Vec3::ZERO);
        let first = voices.lines["claude"].emitter;
        voices.say("claude", vec!["b".into()], Vec3::ZERO);
        assert_eq!(voices.cut, [first]);
        assert_ne!(voices.lines["claude"].emitter, first);
        assert!(voices.waiting("claude") && !voices.waiting("codex") && !voices.idle());
    }
}
