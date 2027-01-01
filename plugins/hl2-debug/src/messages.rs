//! What the player says (`say`) goes to an agent: to the session that follows the game
//! (`crate::session`), else to the installed agent of `prompt_agent` as one request
//! (`crate::prompt`); with neither it is retail's chat, and the console tells how to get an
//! agent.
//!
//! It goes with a snapshot of the moment it was sent, so that the agent looks at what the player
//! meant and not at where the player is by the time it reads. The line names the snapshot's
//! folder and the agent opens there what it needs. Each message has a number and a folder
//! (`store`); `snapshot` is what goes into it. The Bevy adapter copies the state on the frame
//! and writes the files on a thread.
use crate::commands::{Host, Request};
use crate::{prompt, session};
use hl2_ui::console::{Console, Effect};
use hl2_ui::extensions::Chat;
use std::path::Path;

pub(crate) mod logs;
pub mod snapshot;
pub mod store;

/// Retail's chat command.
const COMMAND: &str = "say";
/// How a message's line starts, before the agent's name; the session watcher knows it.
const LINE_START: &str = "Player to";
/// What a message without text says.
const SPOT: &str = "(spot marked)";

/// Sends what the player said to the agent there is; without text it marks the spot for a
/// session. `None` leaves it to retail's `say`: it is not the player's, or no agent is there.
pub(crate) fn send(console: &mut Console, text: &str) -> Option<Effect> {
    if !console.from_player() {
        return None;
    }
    let Some(to) = session::active(console) else {
        return prompt::request(console, text);
    };
    tell_upload(console);
    let text = text.to_owned();
    Some(<Console as Host>::effect(Request::AgentMessage {
        to,
        text,
    }))
}

/// The player's `say` as core hands it over (`Extensions::select_player_chat`).
pub(crate) fn chat(console: &mut Console, text: &str) -> Chat {
    if !console.from_player() {
        return Chat::Left;
    }
    let sent = send(console, text);
    if sent.is_none() {
        // Retail's usage.
        if text.is_empty() {
            return Chat::Left;
        }
        unheard(console, text);
    }
    Chat::Taken(sent)
}

/// Retail's chat line, and how to get an agent that answers.
pub(crate) fn unheard(console: &mut Console, text: &str) {
    console.say_local(text);
    let hint = console.resources().localization.text("#HL2RS_Prompt_Setup");
    console.log(hint);
}

/// Says what goes to the agent's provider, once per run of the game.
pub(crate) fn tell_upload(console: &mut Console) {
    const TOLD: &str = "agent_upload_told";
    if console.extensions.session_value(TOLD).is_none() {
        console.extensions.set_session_value(TOLD, "1");
        let hint = console.resources().localization.text("#HL2RS_AgentUpload");
        console.log(hint);
    }
}

/// The text of a typed `say` line, or one of its other name `prompt`, as it was typed, quotes
/// and semicolons too; `None` for any other line.
pub fn typed(line: &str) -> Option<&str> {
    let (first, rest) = first_word(line);
    let ours = is_say(line) || first.eq_ignore_ascii_case(prompt::COMMAND);
    ours.then_some(rest)
}

pub(crate) fn is_say(line: &str) -> bool {
    first_word(line).0.eq_ignore_ascii_case(COMMAND)
}

pub(crate) fn first_word(line: &str) -> (&str, &str) {
    let line = line.trim();
    let (first, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    (first, rest.trim())
}

/// The line the console shows and logs once the files are there:
/// `Player to Claude #4: make this door wider [d1_trainstation_02, func_door 212] -> <folder>`.
pub fn line(
    to: &str,
    text: &str,
    map: &str,
    aim: Option<&str>,
    saved: Result<(u32, &Path), &str>,
) -> String {
    let text = one_line(text);
    let text = if text.is_empty() { SPOT } else { &text };
    let place = [Some(map), aim].into_iter().flatten();
    let place = place.collect::<Vec<_>>().join(", ");
    match saved {
        Ok((number, folder)) => {
            format!(
                "{LINE_START} {to} #{number}: {text} [{place}] -> {}",
                folder.display()
            )
        }
        Err(error) => format!(
            "{LINE_START} {to}: {text} [{place}] (no snapshot: {})",
            one_line(error)
        ),
    }
}

/// The line of a request to the installed agent `to`.
pub(crate) fn request_line(to: &str, text: &str) -> String {
    format!("{LINE_START} {to}: {}", one_line(text))
}

/// One console line is one message.
pub(crate) fn one_line(text: &str) -> String {
    text.trim().replace(char::is_control, " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_message_keeps_its_characters() {
        assert_eq!(
            typed(r#" SAY  it's "this"; here "#),
            Some(r#"it's "this"; here"#)
        );
        assert_eq!(typed("say"), Some(""));
        assert_eq!(typed("prompt a; b"), Some("a; b"));
        assert_eq!(typed("prompt_agent claude"), None);
        assert_eq!(typed("echo say hi"), None);
    }

    #[test]
    fn the_line_names_the_number_the_place_and_the_folder() {
        let folder = Path::new("/tmp/messages/0004");
        assert_eq!(
            line(
                "Claude",
                "make this door wider",
                "d1_trainstation_02",
                Some("func_door 212"),
                Ok((4, folder))
            ),
            format!(
                "Player to Claude #4: make this door wider [d1_trainstation_02, func_door 212] -> {}",
                folder.display()
            )
        );
        assert_eq!(
            line("Claude", "", "d1_canals_06", None, Ok((5, folder))),
            format!(
                "Player to Claude #5: (spot marked) [d1_canals_06] -> {}",
                folder.display()
            )
        );
        assert_eq!(
            line("agent", "two\nlines", "m", None, Err("disk\nfull")),
            "Player to agent: two lines [m] (no snapshot: disk full)"
        );
    }
}
