//! Requests in the order they were sent: one runs, the others wait for their turn.
use std::collections::VecDeque;

/// Each waits with its pictures and costs money: more than this is taken for a slip.
const MOST: usize = 5;

#[derive(Debug)]
pub(crate) struct Line<T> {
    now: Option<T>,
    waiting: VecDeque<T>,
    /// One was stopped: the next turn stays empty, so that what it left behind is cleared away.
    rest: bool,
}

impl<T> Default for Line<T> {
    fn default() -> Self {
        Self {
            now: None,
            waiting: VecDeque::new(),
            rest: false,
        }
    }
}

impl<T> Line<T> {
    /// Puts a request at the end; how many are before it, or `None` when too many wait.
    pub fn join(&mut self, request: T) -> Option<usize> {
        let ahead = self.waiting.len() + usize::from(self.now.is_some());
        (self.waiting.len() < MOST).then(|| {
            self.waiting.push_back(request);
            ahead
        })
    }

    /// Takes the running request out, or else the one whose turn it is, which `begins`. It is
    /// given back with [`Self::keep`] unless it is over.
    pub fn turn(&mut self, begins: impl FnOnce(&mut T)) -> Option<T> {
        if std::mem::take(&mut self.rest) {
            return None;
        }
        self.now.take().or_else(|| {
            let mut next = self.waiting.pop_front()?;
            begins(&mut next);
            Some(next)
        })
    }

    pub fn keep(&mut self, request: T) {
        self.now = Some(request);
    }

    /// Stops the running request, or else the next one, and with `all` those that wait too;
    /// how many that were.
    pub fn stop(&mut self, all: bool) -> usize {
        let stopped = self.now.take().or_else(|| self.waiting.pop_front());
        let more = if all { self.waiting.len() } else { 0 };
        self.waiting.drain(..more);
        self.rest |= stopped.is_some();
        usize::from(stopped.is_some()) + more
    }

    /// Whether one runs.
    pub fn running(&self) -> bool {
        self.now.is_some()
    }

    /// Whether one runs or waits.
    pub fn busy(&self) -> bool {
        self.now.is_some() || !self.waiting.is_empty()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.now.iter_mut().chain(&mut self.waiting)
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, MOST};

    #[test]
    fn requests_run_one_at_a_time_in_the_order_they_were_sent() {
        let mut line = Line::default();
        assert_eq!(line.join("a"), Some(0));
        assert_eq!(line.turn(|_| {}), Some("a"));
        line.keep("a");
        assert_eq!((line.join("b"), line.join("c")), (Some(1), Some(2)));
        let same = line.turn(|_| panic!("a began before"));
        assert_eq!(same, Some("a"));
        // Over, so it is not given back.
        assert!(!line.running() && line.busy());
        let mut began = "";
        assert_eq!(line.turn(|next| began = *next), Some("b"));
        assert_eq!(began, "b");
    }

    #[test]
    fn stopping_one_leaves_the_others_and_a_turn_to_clear_up() {
        let mut line = Line::default();
        for request in ["a", "b", "c", "d"] {
            line.join(request);
        }
        let a = line.turn(|_| {}).unwrap();
        line.keep(a);
        assert_eq!(line.stop(false), 1);
        assert_eq!(line.turn(|_| {}), None, "cleared up first");
        assert_eq!(line.turn(|_| {}), Some("b"));
        line.keep("b");
        assert_eq!(line.stop(true), 3);
        assert!(!line.busy());
        assert_eq!(line.stop(true), 0);
    }

    #[test]
    fn too_many_are_refused() {
        let mut line = Line::default();
        assert!((0..MOST).all(|n| line.join(n).is_some()));
        assert_eq!(line.join(MOST), None);
    }
}
