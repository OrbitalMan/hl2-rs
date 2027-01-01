//! The last lines of the log as the terminal shows them, for whoever asks later
//! ([`TerminalLog::text`]). What is printed past the log (`println!`, a panic) is not in it.
use bevy::log::tracing_subscriber::{fmt, registry::Registry};
use bevy::log::{BoxedLayer, tracing_subscriber::Layer};
use bevy::prelude::Resource;
use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, PoisonError};

/// Bytes kept: some thousand lines.
const KEPT: usize = 512 * 1024;

#[derive(Default)]
struct Lines {
    lines: VecDeque<String>,
    bytes: usize,
}

#[derive(Resource, Clone, Default)]
pub struct TerminalLog(Arc<Mutex<Lines>>);

impl TerminalLog {
    /// The lines kept, oldest first.
    pub fn text(&self) -> String {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.lines.iter().map(String::as_str).collect()
    }

    /// Formats each event as the terminal's layer does, without its colors.
    pub(crate) fn layer(&self) -> BoxedLayer {
        let log = self.clone();
        fmt::Layer::<Registry>::default()
            .with_ansi(false)
            .with_writer(move || log.clone())
            .boxed()
    }
}

/// An event comes in one call.
impl Write for TerminalLog {
    fn write(&mut self, event: &[u8]) -> io::Result<usize> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let line = String::from_utf8_lossy(event).into_owned();
        kept.bytes += line.len();
        kept.lines.push_back(line);
        while kept.bytes > KEPT
            && let Some(old) = kept.lines.pop_front()
        {
            kept.bytes -= old.len();
        }
        Ok(event.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{KEPT, TerminalLog};
    use bevy::log::tracing::{subscriber::with_default, warn};
    use bevy::log::tracing_subscriber::{layer::SubscriberExt, registry::Registry};
    use std::io::Write;

    #[test]
    fn an_event_is_kept_as_the_terminal_shows_it() {
        let log = TerminalLog::default();
        with_default(Registry::default().with(log.layer()), || {
            warn!(door = 7, "stuck");
        });
        let text = log.text();
        assert!(text.contains(" WARN "), "{text}");
        assert!(text.ends_with("stuck door=7\n"), "{text}");
        assert!(!text.contains('\u{1b}'), "{text}");
    }

    #[test]
    fn the_oldest_lines_go_first() {
        let mut log = TerminalLog::default();
        let line = vec![b'a'; KEPT / 2];
        log.write_all(b"first\n").unwrap();
        log.write_all(&line).unwrap();
        log.write_all(&line).unwrap();
        assert_eq!(log.text().len(), KEPT);
    }
}
