//! A set used for a while and given back: what was in use before `map_ext borrow` returns with
//! `map_ext return`, as it was.

use crate::live::{Loaded, State};
use crate::{Library, MapExtensions};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

/// The set in use before one was borrowed.
pub(crate) struct Before {
    library: Arc<Library>,
    folder: Option<PathBuf>,
    only: Option<BTreeSet<String>>,
    reread: bool,
    style: Option<String>,
    pushed: BTreeSet<String>,
    history: Vec<crate::edits::Step>,
}

impl Before {
    fn of(state: &State) -> Self {
        Self {
            library: state.library.clone(),
            folder: state.folder.clone(),
            only: state.only.clone(),
            reread: state.reread,
            style: state.style.clone(),
            pushed: state.pushed.clone(),
            history: state.history.clone(),
        }
    }
}

impl MapExtensions {
    /// Uses a map file as `load` does, until `give_back`; borrowing again changes what is borrowed.
    pub fn borrow_set(&self, path: &str, style: Option<&str>) -> Result<Loaded, String> {
        let before = {
            let mut state = self.state();
            state.before.take().unwrap_or_else(|| Before::of(&state))
        };
        let loaded = self.take(Some(path), style);
        self.state().before = Some(before);
        loaded
    }

    /// Puts back the set that was in use before; false if none is borrowed, as after another set
    /// was asked for by name.
    pub fn give_back(&self) -> bool {
        let mut state = self.state();
        let Some(before) = state.before.take() else {
            return false;
        };
        state.library = before.library;
        (state.folder, state.only) = (before.folder, before.only);
        (state.reread, state.style) = (before.reread, before.style);
        (state.pushed, state.history) = (before.pushed, before.history);
        true
    }
}
