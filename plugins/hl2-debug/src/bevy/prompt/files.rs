//! What the agent is told: the fixed instruction, this game's commands, the player's words
//! with the snapshot's files, and what the console printed.
pub(super) use crate::messages::logs::shortened;
use crate::messages::store;
use crate::prompt;
use hl2_bevy::ui_host::Console;
use std::path::Path;
use std::time::Duration;

const INSTRUCTION: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/prompt/instruction.md"
));
const COMMANDS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/prompt/commands.md"
));
/// Lines kept to find where new output starts.
const MARK: usize = 3;
/// The console as it was when the request was sent, and every command's help generated per
/// request: both named once in the message store, which also prunes them with the folder.
pub(super) use crate::messages::store::{COMMANDS_FILE, CONSOLE_LOG};
/// Files of this request the agent may read on demand, with the most taken from each. Nothing
/// here is uploaded unless the agent reads it; pictures still come from `look`.
pub(super) const ON_DEMAND: [(&str, usize); 8] = [
    (CONSOLE_LOG, 128 * 1024),
    (COMMANDS_FILE, 64 * 1024),
    (store::SUMMARY, 6 * 1024),
    (store::GEOMETRY, 8 * 1024),
    (store::ENTITIES, 4 * 1024),
    (store::NPCS, 2 * 1024),
    (store::LIGHT, 4 * 1024),
    (store::TERMINAL_LOG, 64 * 1024),
];

pub(super) fn on_demand(name: &str) -> Option<usize> {
    ON_DEMAND
        .iter()
        .find(|(each, _)| *each == name)
        .map(|(_, cap)| *cap)
}

/// The fixed instruction. What every command does is not in it: that list is generated per
/// request into `commands.md` in the snapshot folder, for the agent to read only if needed.
pub(super) fn instruction() -> String {
    format!("{INSTRUCTION}\n{COMMANDS}")
}

/// Every command the agent may run, with its help, as `commands.md`.
pub(super) fn commands(console: &hl2_ui::console::Console) -> String {
    let mut text = String::from("## Every command of this game\n\n");
    for spec in console.extensions.commands.iter() {
        if prompt::refusal(&[spec.name.to_owned()], |_| false).is_none() {
            text.push_str(spec.help);
            text.push('\n');
        }
    }
    text
}

/// The request, without its snapshot: the snapshot's files are the agent's to read on demand
/// (see the instruction), so nothing of them is uploaded unless it asks. `waited` is how long
/// others ran before it.
pub(super) fn message(request: &str, waited: Option<Duration>) -> String {
    let mut text = format!("The player's request:\n{request}\n\n");
    if let Some(waited) = waited {
        text.push_str(&format!(
            "It waited {} s while earlier requests ran. The snapshot and console.log are from when it \
             was sent, so \"this\" and \"here\" mean what they show; the player has moved on since, \
             and those requests may have changed the game and its files. Check before you change \
             something.\n\n",
            waited.as_secs()
        ));
    }
    text.push_str(
        "A snapshot was taken as they sent it and is not attached. `files` lists summary.json, \
         geometry.json, entities.json, npcs.json and light.txt beside console.log, terminal.log \
         and commands.md; read what you need, and take pictures with `look`.\n",
    );
    text
}

pub(super) fn pictures(folder: &Path) -> Vec<Vec<u8>> {
    let files = [store::VIEW, store::UI_VIEW];
    files
        .iter()
        .filter_map(|name| std::fs::read(folder.join(name)).ok())
        .collect()
}

/// The console's lines but for the chat and status ones: the status line stays at the bottom,
/// and no command's answer is one.
fn lines(ui: &Console) -> Vec<&str> {
    let output = ui.source.shell.panel.output.iter();
    let results = output.filter(|line| line.level != source_ui::console::panel::Level::ChatRemote);
    results.map(|line| line.text.as_str()).collect()
}

pub(super) fn mark(ui: &Console) -> Vec<String> {
    let lines = lines(ui);
    let start = lines.len().saturating_sub(MARK);
    lines[start..].iter().map(|&line| line.to_owned()).collect()
}

/// The lines printed after `mark`: the last 50 if it has scrolled away.
pub(super) fn since(ui: &Console, mark: &[String]) -> Vec<String> {
    let lines = lines(ui);
    let found = (mark.len()..=lines.len())
        .rev()
        .find(|&end| lines[end - mark.len()..end].iter().eq(mark));
    let start = found.unwrap_or(lines.len().saturating_sub(50));
    lines[start..].iter().map(|&line| line.to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS_FILE, CONSOLE_LOG, commands, instruction, message, on_demand};
    use crate::messages::store;
    use std::time::Duration;

    #[test]
    fn a_request_that_waited_says_that_its_snapshot_is_old() {
        assert!(!message("a", None).contains("waited"));
        let late = message("a", Some(Duration::from_secs(90)));
        assert!(late.contains("waited 90 s"), "{late}");
    }

    #[test]
    fn the_message_carries_no_snapshot_only_where_it_is() {
        let text = message("hi", None);
        assert!(text.contains("summary.json"), "{text}");
        assert!(text.contains("not attached"), "{text}");
        assert!(!text.contains("## summary.json"), "{text}");
    }

    #[test]
    fn the_commands_list_is_a_file_not_the_instruction() {
        let console = crate::ui_tests::console();
        assert!(!instruction().contains("Every command of this game"));
        let list = commands(&console);
        assert!(list.contains("Every command of this game"), "{list}");
        assert!(list.contains("sv_cheats"), "{list}");
        // Past the read cap the tail commands would be cut with only a "... (cut)" marker:
        // fail here, in a test, rather than silently in a prompt.
        let cap = on_demand(COMMANDS_FILE).unwrap();
        assert!(
            list.len() <= cap,
            "commands list is {} bytes, over the {cap}-byte read cap",
            list.len()
        );
    }

    #[test]
    fn only_this_requests_files_are_on_demand() {
        assert!(on_demand(CONSOLE_LOG).is_some());
        assert!(on_demand(COMMANDS_FILE).is_some());
        for name in [store::SUMMARY, store::LIGHT, store::TERMINAL_LOG] {
            assert!(on_demand(name).is_some(), "{name}");
            assert!(message("hi", None).contains(name), "{name}");
        }
        assert!(on_demand("../console.log").is_none());
        assert!(
            on_demand(store::VIEW).is_none(),
            "pictures come from look, not read_file"
        );
    }
}
