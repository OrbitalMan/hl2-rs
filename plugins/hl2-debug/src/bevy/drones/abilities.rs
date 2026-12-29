//! What drones do besides flying and looking (`crate::drone::ability`), in the game. A question
//! that needs the sounds or the models is answered by the system that flies the drones, a frame
//! or more after it was asked; until then `Abilities::busy` keeps an agent's answer open.
use super::beams::Beams;
use super::sound_log::{Heard, Kept, SoundLog};
use super::voices::{Stage, Told, Voices};
use super::{Pose, State, Vec3, drone, json, model_name, player};
use crate::drone::Roster;
use crate::drone::ability::{self, Ability};
use bevy::ecs::system::SystemParam;
use bevy::prelude::{Commands, Entity, Query, Res, ResMut};
use hl2_bevy::loose_models::{LooseModels, Sequence};
use hl2_bevy::runtime_props::RuntimeProps;
use hl2_bevy::ui_host::Console;
use hl2_bevy::{Audio, SoundPlayer, gameplay::Gameplay, simulation::Simulation};
use serde_json::Value;
use source_assets::captions::Captions;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// A model or the sounds that are not there after this many seconds do not come.
const PATIENCE: f64 = 10.;

/// What of the game the abilities work on.
#[derive(SystemParam)]
pub struct Senses<'w, 's> {
    commands: Commands<'w, 's>,
    audio: Option<ResMut<'w, Audio>>,
    props: Option<Res<'w, RuntimeProps>>,
    players: Query<'w, 's, (Entity, &'static mut SoundPlayer)>,
    log: Res<'w, SoundLog>,
    game: Option<ResMut<'w, Gameplay>>,
    effects: Option<ResMut<'w, hl2_bevy::Effects>>,
}

enum Wish {
    Say(Vec<String>),
    /// The sequences of its model, and the one to play.
    Anim(Option<String>),
}

struct Asked {
    name: String,
    wish: Wish,
    /// By the drones' clock.
    since: f64,
}

/// A `listen` that runs.
struct Ear {
    name: String,
    radius: f32,
    seconds: Option<f32>,
    agent: bool,
    /// When it began by the drones' clock, and the next sound to tell.
    begun: Option<(f64, u64)>,
    told: usize,
    dropped: usize,
    done: bool,
}

#[derive(Default)]
pub struct Abilities {
    asked: Vec<Asked>,
    ears: Vec<Ear>,
    voices: Voices,
    /// Drones whose line has not begun.
    opening: BTreeSet<String>,
    beams: Beams,
    captions: Option<Arc<Captions>>,
    /// The sounds of late and the model's sequences, once there: what is in them is answered at
    /// once, which is all that a remote console gets for an answer.
    log: Option<SoundLog>,
    sequences: Option<Vec<Sequence>>,
    /// The map changed: what was said there ends.
    hush: bool,
}

impl Abilities {
    /// Whether an answer is still to come.
    pub fn busy(&self) -> bool {
        !self.asked.is_empty() || !self.ears.is_empty() || !self.opening.is_empty()
    }

    /// Whether something of them has to be looked after without a drone.
    pub fn listening(&self) -> bool {
        !self.ears.is_empty()
    }

    /// Whether `name` currently has an active or queued voice line.
    pub fn speaking(&self, name: &str) -> bool {
        self.voices.active(name)
    }

    pub fn read(&mut self, captions: &Option<Arc<Captions>>) {
        self.captions.clone_from(captions);
    }

    pub fn map_changed(&mut self) {
        self.asked.clear();
        self.ears.clear();
        self.opening.clear();
        self.hush = true;
    }

    pub fn forget(&mut self, name: &str) {
        self.asked.retain(|asked| asked.name != name);
        self.ears.retain(|ear| ear.name != name);
        self.opening.remove(name);
    }

    fn caption(&self, sound: &str) -> Option<String> {
        caption(self.captions.as_deref(), sound)
    }
}

/// What the captions say a sound is; of a line with a man's and a woman's caption, his.
fn caption(captions: Option<&Captions>, sound: &str) -> Option<String> {
    let captions = captions?;
    let found = ["", "_male", "_female"]
        .iter()
        .find_map(|voice| captions.get(&format!("{sound}{voice}")))?;
    Some(ability::plain(found)).filter(|text| !text.is_empty())
}

/// No line is for an order whose answer comes later.
type Answer = Result<Vec<String>, String>;

impl State {
    pub fn ability(
        &mut self,
        (name, ability): (String, Ability),
        (sim, game): (&Simulation, &Gameplay),
        agent: bool,
    ) -> Answer {
        let name = match name.is_empty() {
            true => self.roster.only()?.name.clone(),
            false => name,
        };
        if name != drone::PLAYER {
            self.roster.get(&name)?;
        }
        let wish = match ability {
            Ability::Listen { radius, seconds } => {
                let most = match agent {
                    true => ability::AGENT_SECONDS,
                    false => f32::MAX,
                };
                self.abilities.ears.push(Ear {
                    name,
                    radius,
                    seconds: seconds.map(|s| s.min(most)),
                    agent,
                    begun: None,
                    told: 0,
                    dropped: 0,
                    done: false,
                });
                let log = self.abilities.log.clone();
                return Ok(log.map_or(Vec::new(), |log| self.hear(&log.kept(), sim, game)));
            }
            Ability::Flashlight(on) => {
                self.roster.get_mut(&name)?.flashlight = on;
                let told = json!({"name": name, "on": on});
                return Ok(vec![drone::told("flashlight", told)]);
            }
            Ability::Say(sounds) => Wish::Say(sounds),
            Ability::Anim(Some(word)) if word == ability::REST => {
                self.roster.get_mut(&name)?.sequence = None;
                let told = json!({"name": name, "playing": null});
                return Ok(vec![drone::told("anim", told)]);
            }
            Ability::Anim(sequence) => {
                if let Some(told) = self.play(&name, sequence.as_deref()) {
                    return Ok(told.into_iter().collect());
                }
                Wish::Anim(sequence)
            }
        };
        let since = self.clock;
        self.abilities.asked.push(Asked { name, wish, since });
        Ok(Vec::new())
    }

    /// Moves everything on by a frame and returns what there is to tell.
    pub fn use_abilities(
        &mut self,
        senses: &mut Senses,
        (sim, ui): (&Simulation, &Console),
        models: &LooseModels,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        let lit = self.roster.drones.iter().filter(|d| d.flashlight);
        let lit = lit.map(|d| (d.name.clone(), self.pictures.lights(d)));
        let lit: BTreeMap<String, Pose> = lit.collect();
        let commands = &mut senses.commands;
        self.abilities.beams.show(commands, &lit, (sim, ui));
        if let Some(effects) = senses.effects.as_deref_mut() {
            let beams = self.volumetric_beams(sim);
            effects.set_extra_beams(beams);
        }
        if self.abilities.sequences.is_none() {
            // They are all of one model.
            let mut drones = self.roster.drones.iter();
            let known = drones.find_map(|d| models.sequences(&model_name(&d.name)));
            self.abilities.sequences = known.map(<[_]>::to_vec);
        }
        for asked in std::mem::take(&mut self.abilities.asked) {
            let answer = match &asked.wish {
                Wish::Say(sounds) => self.say(&asked.name, sounds, senses),
                Wish::Anim(wanted) => self.play(&asked.name, wanted.as_deref()),
            };
            match answer {
                Some(line) => lines.extend(line),
                None if self.clock - asked.since < PATIENCE => self.abilities.asked.push(asked),
                None => lines.push(format!("{}: nothing to do it with yet", drone::PREFIX)),
            }
        }
        lines.extend(self.speak(senses, sim));
        if let (log, Some(game)) = (&senses.log, &senses.game) {
            lines.extend(self.hear(&log.kept(), sim, game));
            let wanted = !self.roster.drones.is_empty() || !self.abilities.ears.is_empty();
            log.keep(wanted);
            self.abilities.log.get_or_insert_with(|| (**log).clone());
        }
        lines
    }

    /// Volumetric glare and light cone beams for visible lit drones, omitted whenever drone
    /// vision (`drone watch`, `drone picture`) or the player-view veil is active.
    fn volumetric_beams(
        &self,
        sim: &Simulation,
    ) -> Vec<hl2_simulation::ai::scanner::spotlight::Beam> {
        if self.veil > 0 || self.pictures.busy() || sim.background_level {
            return Vec::new();
        }
        let eye = Vec3::from_array(sim.view_origin().to_array());
        let watched = self.roster.watched().map(|d| d.name.as_str());
        let mut out = Vec::new();
        for drone in &self.roster.drones {
            if !drone.flashlight || watched == Some(drone.name.as_str()) {
                continue;
            }
            let origin = drone.body.pose.origin + drone.body.bob();
            if origin.distance(eye) < super::IN_THE_FACE {
                continue;
            }
            let (start, forward) = match self.light_poses.get(&drone.name) {
                Some(&(local_pos, local_rot)) => {
                    let rot = drone.body.pose.rotation();
                    let fwd = (rot * local_rot) * Vec3::X;
                    (origin + rot * local_pos, fwd)
                }
                None => {
                    let fwd = drone.body.pose.forward();
                    (origin + fwd * 12.5, fwd)
                }
            };
            const REACH: f32 = hl2_simulation::ai::scanner::spotlight::DEFAULT_REACH;
            let end = sim
                .physics
                .impact_ray(start, forward, REACH)
                .map_or(start + forward * REACH, |hit| hit.position);
            let width = 32. * (start.distance(end) / REACH).clamp(0.25, 1.);
            out.push(hl2_simulation::ai::scanner::spotlight::Beam {
                entity: usize::MAX,
                start,
                end,
                width,
                end_width: width,
                color: [255; 3],
                intensity: 24.,
                halo_size: 32.,
                halo_hdr: 0.75,
            });
        }
        out
    }

    /// `None` while the sounds are not there yet.
    fn say(
        &mut self,
        name: &str,
        sounds: &[String],
        senses: &mut Senses,
    ) -> Option<Option<String>> {
        let audio = senses.audio.as_ref().filter(|audio| audio.is_ready())?;
        let known = |sound: &str| match sound.starts_with(['!', '#']) {
            true => Err("sentences are not played this way".to_owned()),
            false => audio.missing_waves(sound).map(drop),
        };
        let origin = self.roster.get(name).ok()?.body.pose.origin;
        let strange = sounds.iter().find_map(|s| Some((s, known(s).err()?)));
        let Some((strange, why)) = strange else {
            self.abilities.voices.say(name, sounds.to_vec(), origin);
            self.abilities.opening.insert(name.to_owned());
            return Some(None);
        };
        // Several words that are no sound at all are what the sound is to say.
        let all = sounds.iter().all(|sound| known(sound).is_err());
        let asked = if all {
            sounds.join(" ")
        } else {
            strange.clone()
        };
        let captions = |sound: &str| self.abilities.caption(sound);
        let close = ability::close(&asked, audio.sound_names(), &captions);
        let told = json!({"name": name, "asked": asked, "error": why, "close": close});
        Some(Some(drone::told("say", told)))
    }

    /// Lets the voices follow the bodies and tells how they began.
    fn speak(&mut self, senses: &mut Senses, sim: &Simulation) -> Vec<String> {
        let State {
            roster, abilities, ..
        } = self;
        let hush = std::mem::take(&mut abilities.hush);
        if abilities.voices.idle() {
            return Vec::new();
        }
        let audio = senses.audio.as_mut().filter(|audio| audio.is_ready());
        let (Some(audio), Some(game)) = (audio, &mut senses.game) else {
            // Said to a map that is gone.
            abilities.hush = hush;
            return Vec::new();
        };
        let mut stage = Stage {
            commands: &mut senses.commands,
            audio,
            props: senses.props.as_ref(),
            game,
            sim,
        };
        let place = |name: &str| {
            let drone = roster.get(name).ok().filter(|_| !hush)?;
            Some(drone.body.pose.origin)
        };
        let voices = &mut abilities.voices;
        let mut lines = Vec::new();
        for (name, sound, how) in voices.step(&mut stage, &mut senses.players, &place) {
            let captions = abilities.captions.as_deref();
            let mut told = json!({"name": name, "sound": sound});
            match how {
                // The later sounds of a line would be told into the next answer.
                Told::Started { .. } if !abilities.opening.remove(&name) => continue,
                Told::Started { wave, seconds } => {
                    (told["wave"], told["seconds"]) = (json!(wave), json!(seconds));
                    told["caption"] = json!(caption(captions, &sound));
                }
                Told::Failed(error) => told["error"] = json!(error),
            }
            lines.push(drone::told("say", told));
        }
        (abilities.opening).retain(|name| abilities.voices.waiting(name));
        lines
    }

    /// `None` while the model is not read.
    fn play(&mut self, name: &str, wanted: Option<&str>) -> Option<Option<String>> {
        let known = self.abilities.sequences.take()?;
        let told = self.anim(name, wanted, &known);
        self.abilities.sequences = Some(known);
        Some(told)
    }

    fn anim(&mut self, name: &str, wanted: Option<&str>, known: &[Sequence]) -> Option<String> {
        let drone = self.roster.get_mut(name).ok()?;
        let of = |wanted: &str| known.iter().find(|s| s.name.eq_ignore_ascii_case(wanted));
        let told = match wanted.map(|wanted| (wanted, of(wanted))) {
            Some((_, Some(found))) => {
                drone.sequence = Some((found.name.clone(), 0.));
                json!({"name": name, "playing": found.name, "seconds": found.seconds,
                    "loops": found.looping})
            }
            other => {
                let list = known
                    .iter()
                    .map(|s| json!({"sequence": s.name, "seconds": s.seconds, "loops": s.looping}));
                let list: Vec<Value> = list.collect();
                let playing = drone.sequence.as_ref().map(|s| &s.0);
                let mut told = json!({"name": name, "playing": playing, "sequences": list});
                if let Some((wanted, _)) = other {
                    told["error"] = json!(format!("no sequence {wanted}"));
                }
                told
            }
        };
        Some(drone::told("anim", told))
    }

    fn hear(&mut self, log: &Kept, sim: &Simulation, game: &Gameplay) -> Vec<String> {
        let mut lines = Vec::new();
        if !log.ready() {
            return lines;
        }
        let State {
            roster,
            abilities,
            clock,
            ..
        } = self;
        let captions = abilities.captions.as_deref();
        abilities.ears.retain_mut(|ear| {
            let place = (roster.get(&ear.name).map(|d| d.pose)).unwrap_or_else(|_| player(sim));
            let around = Around {
                place,
                player: player(sim).origin,
                game,
                captions,
            };
            lines.extend(ear.hear(log, &around, *clock));
            !ear.done
        });
        lines
    }
}

/// Where a `listen` is, and what its sounds are told with.
struct Around<'a> {
    place: Pose,
    player: Vec3,
    game: &'a Gameplay,
    captions: Option<&'a Captions>,
}

impl Ear {
    /// The lines since the last call: the recent sounds first, the new ones after them.
    fn hear(&mut self, log: &Kept, around: &Around, clock: f64) -> Vec<String> {
        let radius = self.radius;
        let told = |heard: &Heard| Some(line(sound(heard, radius, around)?));
        let mut lines: Vec<String> = Vec::new();
        let begun = self.begun.unwrap_or_else(|| {
            lines.extend((log.heard().rev().filter_map(told)).take(ability::RECENT));
            lines.reverse();
            (clock, log.next())
        });
        let most = match self.agent {
            true => ability::AGENT_LIVE,
            false => ability::LIVE,
        };
        let new = log.heard().filter(|heard| heard.number >= begun.1);
        for told in new.filter_map(told) {
            if self.told < most {
                lines.push(told);
                self.told += 1;
            } else {
                self.dropped += 1;
            }
        }
        self.begun = Some((begun.0, log.next()));
        self.done = (self.seconds).is_none_or(|seconds| clock - begun.0 >= f64::from(seconds));
        if self.done {
            let mut end = json!({"done": true, "name": self.name, "radius": radius});
            if let Some(seconds) = self.seconds {
                (end["seconds"], end["sounds"]) = (json!(seconds), json!(self.told));
            }
            if self.dropped > 0 {
                end["dropped"] = json!(self.dropped);
            }
            lines.push(line(end));
        }
        lines
    }
}

fn line(told: Value) -> String {
    drone::told("listen", told)
}

/// A sound as it is told, if it carries to the listener: one that started within the radius, or
/// one that has no distance.
fn sound(heard: &Heard, radius: f32, around: &Around) -> Option<Value> {
    let origin = heard.origin.unwrap_or(around.player);
    let distance = origin.distance(around.place.origin);
    let everywhere = heard.soundlevel <= 0.;
    if distance > radius && !everywhere {
        return None;
    }
    let entity = heard.entity.and_then(|id| {
        let entity = around.game.world.entities.get(id)?;
        let mut who = json!({"id": id, "class": entity.class(), "name": entity.get("targetname")});
        if heard.likely {
            who["likely"] = json!(true);
        }
        Some(who)
    });
    let tenth = crate::geometry::tenth;
    let mut told = json!({
        "time": tenth(heard.time as f32), "sound": heard.name, "entity": entity,
        "origin": heard.origin.map(|o| o.to_array().map(tenth)), "distance": tenth(distance),
    });
    if heard.of_drone {
        told["drone"] = json!(true);
    }
    if everywhere {
        told["everywhere"] = json!(true);
    }
    if !heard.name.eq_ignore_ascii_case(&heard.wave) {
        told["wave"] = json!(heard.wave);
    }
    if let Some(seconds) = heard.seconds {
        told["seconds"] = json!(tenth(seconds));
    }
    if heard.playing {
        told["playing"] = json!(true);
    }
    if let Some(caption) = caption(around.captions, &heard.name) {
        told["caption"] = json!(caption);
    }
    Some(told)
}

/// The drones' lights as a picture's fingerprint counts them.
pub fn lights(roster: &Roster) -> Vec<Pose> {
    let lit = roster.drones.iter().filter(|d| d.flashlight);
    lit.map(|d| d.pose).collect()
}
