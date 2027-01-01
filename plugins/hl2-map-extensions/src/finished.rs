//! Light that comes later than the map it is for. A map may start with a draft of its light; the
//! finished one is then made beside the game, of the same files on the same map, and takes the
//! draft's place as another version of the map that differs in its light alone.

use crate::bake::{Cache, Crew, Lights, Missing, Supply};
use crate::{Library, MapExtensions};
use modkit_core::World;
use modkit_core::world_extension::ModelShapes;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

/// The light of a map as it was built.
#[derive(Clone, Default)]
pub(crate) struct Light {
    pub(crate) lights: Lights,
    step: u64,
    /// The map before its files, while it waits for its finished light.
    bare: Option<Arc<World>>,
    /// It took the place of a draft, and nothing else is new.
    pub(crate) finishes: bool,
}

impl Light {
    /// What tells a version of a map from others: the set that made it, and its light.
    pub(crate) fn version(&self, set: u64) -> u64 {
        version(set, self.step)
    }
}

fn version(set: u64, step: u64) -> u64 {
    let mut all = DefaultHasher::new();
    (set, step).hash(&mut all);
    all.finish()
}

/// What is known of it between two builds.
#[derive(Default)]
pub(crate) struct Later {
    /// What a file gets that has no light yet.
    pub(crate) missing: Missing,
    /// How often finished light took the place of a draft.
    step: u64,
    /// The light for the next build.
    made: Option<Finished>,
    job: Option<Job>,
}

/// The finished light of a map's files, and the set it is of.
pub struct Finished {
    set: u64,
    lights: Lights,
}

/// A bake beside the game. Dropped, it stops.
struct Job {
    set: u64,
    library: Arc<Library>,
    crew: Crew,
    done: Receiver<Lights>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.crew.call_off();
    }
}

/// How the finished light of the map on screen gets on.
pub enum Progress {
    /// It has it, or none can be made.
    Nothing,
    UnderWay,
    Made(Finished),
    Failed(String),
}

/// What a bake beside the game runs on.
pub type Spawn<'a> = dyn Fn(Box<dyn FnOnce() + Send>) -> std::io::Result<()> + 'a;
pub type Shapes = Arc<dyn ModelShapes + Send + Sync>;

/// What one build of a map needs to know of its light.
pub(crate) struct Ahead {
    known: Lights,
    missing: Missing,
    step: u64,
    bare: Option<World>,
}

impl Ahead {
    pub(crate) fn supply<'a>(&'a self, bakes: &'a Cache) -> Supply<'a> {
        Supply::new(bakes, &self.known, self.missing)
    }

    /// The light of the map that was built with what `given` came to, and whether there was a draft.
    pub(crate) fn light(self, (given, drafted): (Lights, bool)) -> Light {
        let finishes = !self.known.is_empty();
        Light {
            lights: given,
            step: self.step,
            // Light that was made for the map and did not fit is not made over and over.
            bare: self.bare.filter(|_| drafted && !finishes).map(Arc::new),
            finishes,
        }
    }
}

impl MapExtensions {
    /// Has maps whose light would take long start with a draft of it. Without, they wait.
    pub fn draft_light(&self) {
        self.state().later.missing = Missing::Draft;
    }

    /// What `library` makes of a map now, with its light.
    pub(crate) fn version(&self, library: &Library, (game, map): (&str, &str)) -> u64 {
        version(library.fingerprint(game, map), self.state().later.step)
    }

    /// Before `library` builds a map from the bare `world`. A bake for anything else stops.
    pub(crate) fn ahead(
        &self,
        library: &Library,
        (game, map): (&str, &str),
        world: &World,
    ) -> Ahead {
        let set = library.fingerprint(game, map);
        let mut state = self.state();
        let later = &mut state.later;
        later.job.take_if(|job| job.set != set);
        let made = later.made.take().filter(|made| made.set == set);
        let (missing, step) = (later.missing, later.step);
        drop(state);
        let own = library.maps.iter().any(|file| file.is_for(game, map));
        Ahead {
            known: made.map(|made| made.lights).unwrap_or_default(),
            missing,
            step,
            bare: (own && missing == Missing::Draft).then(|| world.clone()),
        }
    }

    /// Has the finished light of the map on screen made, if that shows a draft and it is not
    /// under way, and tells how it gets on.
    pub fn finish_light(&self, shapes: &Shapes, spawn: &Spawn<'_>) -> Progress {
        let state = &mut *self.state();
        let Some(shown) = &state.shown else {
            return Progress::Nothing;
        };
        let Some(bare) = &shown.light.bare else {
            return Progress::Nothing;
        };
        // Edits made on the running map are in its set at once.
        let (library, (game, map)) = (&shown.library, &shown.name);
        let job = &mut state.later.job;
        if let Some(job) = job.as_mut().filter(|j| !Arc::ptr_eq(&j.library, library))
            && job.set == library.fingerprint(game, map)
        {
            job.library = library.clone();
        }
        let current = |job: &Job| Arc::ptr_eq(&job.library, library);
        let Some(job) = job.take().filter(current) else {
            let on = (shown.name.clone(), bare.clone());
            let with = (self.bakes.clone(), shapes.clone());
            return match Job::start(library.clone(), on, with, spawn) {
                Ok(job) => {
                    state.later.job = Some(job);
                    Progress::UnderWay
                }
                Err(error) => Progress::Failed(error.to_string()),
            };
        };
        match job.done.try_recv() {
            Ok(lights) => Progress::Made(Finished {
                set: job.set,
                lights,
            }),
            Err(TryRecvError::Empty) => {
                state.later.job = Some(job);
                Progress::UnderWay
            }
            Err(TryRecvError::Disconnected) => Progress::Failed("its bake broke off".to_owned()),
        }
    }

    /// Has the next build of the map on screen show this light.
    pub fn show_light(&self, made: Finished) {
        let later = &mut self.state().later;
        later.step += 1;
        later.made = Some(made);
    }
}

impl crate::live::State {
    /// The line of `map_ext status`, of a map with files.
    pub(crate) fn light_status(&self) -> Option<&'static str> {
        let light = &self.shown.as_ref()?.light;
        Some(match (&light.bare, &self.later.job) {
            (None, _) => "light: finished",
            (Some(_), Some(_)) => "light: a draft, the finished one is under way",
            (Some(_), None) => "light: a draft",
        })
    }
}

impl Job {
    fn start(
        library: Arc<Library>,
        ((game, map), bare): ((String, String), Arc<World>),
        (bakes, shapes): (Arc<Cache>, Shapes),
        spawn: &Spawn<'_>,
    ) -> std::io::Result<Self> {
        let (tell, done) = sync_channel(1);
        let job = Self {
            set: library.fingerprint(&game, &map),
            library: library.clone(),
            crew: Crew::beside_the_game(),
            done,
        };
        let crew = job.crew.clone();
        spawn(Box::new(move || {
            let on = (&*game, &*map);
            let made = crew.run(|| {
                let none = Lights::new();
                let mut supply = Supply::new(&bakes, &none, Missing::Bake).of_crew(crew.clone());
                let mut world = Arc::unwrap_or_clone(bare);
                library.apply(on, &mut world, (&mut supply, &*shapes));
                supply.given
            });
            if let Some(lights) = made {
                library.tidy_light(on, &bakes);
                // Nobody may be waiting any more.
                let _ = tell.send(lights);
            }
        }))?;
        Ok(job)
    }
}

#[cfg(test)]
mod owned_tests;
