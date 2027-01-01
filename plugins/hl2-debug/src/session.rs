//! Whether an agent session follows the game: its watcher says so over the remote console and
//! renews that while it runs, so a session that broke off ends by itself.
use hl2_ui::console::Console;
use hl2_ui::console::commands::{Spec, command};
use source_ui::console::command::Arg;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const COMMAND: &str = "agent_session";
/// Session values: the second it ends, and who it is.
const ENDS: &str = "agent_session_ends";
const NAME: &str = "agent_session_name";
/// A session that has not given its name.
const UNNAMED: &str = "agent";
/// The longest one renewal lasts.
const LONGEST: u64 = 3600;

pub(crate) const SPEC: Spec = command(
    COMMAND,
    "agent_session <seconds> [name]: over RCON, an agent session follows the game for that long; 0 ends it",
    &[Arg::Free, Arg::Free],
    |console, spec, args| {
        let (seconds, name) = match args {
            [seconds] => (seconds, None),
            [seconds, name] if crate::agent::valid_speaker(name) => (seconds, Some(name)),
            _ => return Err(spec.usage()),
        };
        let seconds: u64 = seconds.parse().map_err(|_| spec.usage())?;
        if !console.remote.from_rcon {
            return Err(spec.usage());
        }
        renew(console, now(), seconds, name.map(String::as_str));
        Ok(None)
    },
);

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

fn renew(console: &mut Console, now: u64, seconds: u64, name: Option<&str>) {
    let ends = now + seconds.min(LONGEST);
    let values = &mut console.extensions;
    values.set_session_value(ENDS, ends.to_string());
    if let Some(name) = name {
        values.set_session_value(NAME, name);
    } else if seconds == 0 {
        values.set_session_value(NAME, UNNAMED);
    }
}

/// The agent of the session that follows the game now.
pub(crate) fn active(console: &Console) -> Option<String> {
    at(console, now())
}

fn at(console: &Console, now: u64) -> Option<String> {
    let values = &console.extensions;
    let ends: u64 = values.session_value(ENDS)?.parse().ok()?;
    (now < ends).then(|| values.session_value(NAME).unwrap_or(UNNAMED).to_owned())
}

#[cfg(test)]
mod tests {
    use super::{active, at, renew};
    use crate::ui_tests::console;

    #[test]
    fn a_session_lasts_until_it_is_not_renewed() {
        let mut console = console();
        assert_eq!(at(&console, 100), None);
        renew(&mut console, 100, 120, None);
        assert_eq!(at(&console, 219).as_deref(), Some("agent"));
        renew(&mut console, 200, 120, Some("Codex"));
        renew(&mut console, 300, 120, None);
        assert_eq!(at(&console, 419).as_deref(), Some("Codex"));
        assert_eq!(at(&console, 420), None);
        renew(&mut console, 400, 0, None);
        assert_eq!(at(&console, 400), None);
    }

    #[test]
    fn only_the_remote_console_starts_one() {
        let mut console = console();
        console.submit_local("agent_session 60 Codex");
        assert_eq!(active(&console), None);
        console.remote.from_rcon = true;
        console.execute("agent_session 60 Player");
        assert_eq!(active(&console), None, "a reserved name");
        console.execute("agent_session 60 Codex");
        assert_eq!(active(&console).as_deref(), Some("Codex"));
        console.execute("agent_session 0");
        assert_eq!(active(&console), None);
    }
}
