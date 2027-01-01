//! The state that a run's `--report` writes, for whoever asks while the game runs. It takes
//! milliseconds to build and is only built when asked for.
use bevy::prelude::Resource;
use serde_json::Value;
use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Resource, Default)]
pub struct StateReports(Vec<Sender<Value>>);

impl StateReports {
    /// The state at the end of this frame. Nothing comes while a map loads or without one.
    pub fn ask(&mut self) -> Receiver<Value> {
        let (sender, receiver) = channel();
        self.0.push(sender);
        receiver
    }

    pub(crate) fn asked(&self) -> bool {
        !self.0.is_empty()
    }

    pub(crate) fn answer(&mut self, state: impl Fn() -> Value) {
        if self.asked() {
            let state = state();
            for asker in self.0.drain(..) {
                // Who no longer waits needs none.
                let _ = asker.send(state.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StateReports;

    #[test]
    fn the_state_is_built_only_for_those_who_ask() {
        let mut reports = StateReports::default();
        reports.answer(|| unreachable!("nobody asked"));
        let (one, two) = (reports.ask(), reports.ask());
        reports.answer(|| 7.into());
        assert_eq!((one.recv(), two.recv()), (Ok(7.into()), Ok(7.into())));
        assert!(!reports.asked());
    }
}
