//! The parallel work of a bake, and how one that is no longer wanted stops: it unwinds from where
//! it is to whoever started it, so that nothing half made is ever looked at or kept. Nothing between
//! the two has to know.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Who does the work of a bake, until it is called off. The copies are of one crew.
#[derive(Clone, Default)]
pub(crate) struct Crew {
    off: Arc<AtomicBool>,
    beside_the_game: bool,
}

/// What unwinds.
struct CalledOff;

impl Crew {
    pub(crate) fn beside_the_game() -> Self {
        Self {
            beside_the_game: true,
            ..Self::default()
        }
    }

    /// How many work at once. Beside the game three cores in five: with more, frames wait.
    fn size(&self) -> usize {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        match self.beside_the_game {
            true => (cores * 3 / 5).max(1),
            false => cores,
        }
    }

    pub(crate) fn call_off(&self) {
        self.off.store(true, Ordering::Relaxed);
    }
    fn is_off(&self) -> bool {
        self.off.load(Ordering::Relaxed)
    }

    /// What `work` of this crew comes to, unless it is called off before its end.
    pub(crate) fn run<R>(&self, work: impl FnOnce() -> R) -> Option<R> {
        match catch_unwind(AssertUnwindSafe(work)) {
            Ok(done) => (!self.is_off()).then_some(done),
            Err(why) if why.is::<CalledOff>() => None,
            Err(why) => resume_unwind(why),
        }
    }

    /// Runs `work` on every item, on many cores; the results keep the items' order.
    pub(super) fn each<T: Sync, R: Send>(
        &self,
        items: &[T],
        work: impl Fn(&T) -> R + Sync,
    ) -> Vec<R> {
        let size = self.size();
        let chunk = items.len().div_ceil(size * 128).max(1);
        let next = AtomicUsize::new(0);
        let mut parts = std::thread::scope(|scope| {
            let worker = || {
                let mut done = Vec::new();
                while !self.is_off() {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(part) = items.chunks(chunk).nth(n) else {
                        break;
                    };
                    done.push((n, part.iter().map(&work).collect::<Vec<R>>()));
                }
                done
            };
            let workers: Vec<_> = (0..size).map(|_| scope.spawn(worker)).collect();
            let done = workers
                .into_iter()
                .flat_map(|w| w.join().expect("a light worker"));
            done.collect::<Vec<_>>()
        });
        if self.is_off() {
            resume_unwind(Box::new(CalledOff));
        }
        parts.sort_by_key(|(n, _)| *n);
        parts.into_iter().flat_map(|(_, part)| part).collect()
    }
}

/// The same for a moment's work, which nobody calls off.
pub(super) fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    Crew::default().each(items, work)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_that_is_called_off_ends_at_once_and_comes_to_nothing() {
        let items: Vec<usize> = (0..100_000).collect();
        let crew = Crew::default();
        let double = || crew.each(&items, |n| n * 2);
        assert_eq!(crew.run(double).unwrap()[99_999], 199_998);
        let (seen, after) = (AtomicUsize::new(0), AtomicBool::new(false));
        let stopped = crew.run(|| {
            crew.each(&items, |_| {
                seen.fetch_add(1, Ordering::Relaxed);
                crew.call_off();
            });
            after.store(true, Ordering::Relaxed);
        });
        assert!(stopped.is_none() && !after.into_inner());
        assert!(seen.into_inner() < items.len() / 2);
        // Work that was done just before comes to nothing either.
        let late = Crew::default();
        assert_eq!(late.run(|| late.call_off()), None);
    }

    #[test]
    #[should_panic(expected = "a light worker")]
    fn a_fault_in_the_work_is_not_taken_for_that() {
        let crew = Crew::default();
        crew.run(|| crew.each(&[1], |_| panic!("a fault")));
    }
}
