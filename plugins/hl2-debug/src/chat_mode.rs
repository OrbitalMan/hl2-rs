//! Console prefixes for chat and prompts.
//! What follows one is sent as typed, before command tokenization, and stays out of the saved
//! history; a line with the prefix erased is a command.
use crate::{messages, prompt};
use hl2_ui::console::Console;
use hl2_ui::extensions::{Extensions, LocalSubmit};

const OWNER: &str = "hl2-debug";
/// Owner of the submission handler and prefix of each mode.
const MODES: [(&str, &str); 3] = [
    (OWNER, ""),
    ("hl2-debug chat", "say "),
    ("hl2-debug prompt", "prompt "),
];
/// The former number of `prompt`; keys bound to it go on opening it.
const OLD_PROMPT: usize = 3;

pub(super) fn install(extensions: &mut Extensions) -> Result<(), String> {
    extensions.set_local_submit(OWNER, Some(route as LocalSubmit))
}

pub(super) fn current(console: &Console) -> Option<usize> {
    MODES
        .iter()
        .position(|(owner, _)| console.extensions.has_local_submit(owner))
}

pub(super) fn configure(console: &mut Console, mode: Option<usize>) -> Result<(), String> {
    let current = current(console).ok_or("missing local chat handler")?;
    let mode = mode.map(|mode| if mode == OLD_PROMPT { 2 } else { mode });
    let selected = mode.unwrap_or(current);
    if mode.is_some() {
        let &(owner, prefix) = MODES.get(selected).ok_or("invalid chat mode")?;
        console
            .extensions
            .set_local_submit(MODES[current].0, None)?;
        console.extensions.set_local_submit(owner, Some(route))?;
        console.shell.panel.editor.set_prefill(prefix);
    }
    console.log(format!("chat_mode = {selected}"));
    Ok(())
}

fn route(console: &mut Console, line: &str) -> bool {
    // A typed `prompt` goes as written too.
    if let Some(text) = prompt::typed(line) {
        if let Some(effect) = prompt::start(console, text) {
            console.defer(effect);
        }
        return true;
    }
    let Some(effect) = messages::typed(line).and_then(|text| messages::send(console, text)) else {
        return false;
    };
    console.defer(effect);
    true
}

#[cfg(test)]
mod tests {
    use crate::commands::Request;
    use crate::ui_tests::console;
    use hl2_ui::console::{Console, Effect};

    fn message(text: &str) -> Effect {
        Effect::Extension(serde_json::to_value(Request::AgentMessage(text.into())).unwrap())
    }

    /// What the host is asked for with the next tick.
    fn sent(console: &mut Console) -> Vec<Effect> {
        let effects = console.tick(0.);
        let ours = |e: &Effect| matches!(e, Effect::Extension(_));
        effects.into_iter().filter(ours).collect()
    }

    /// A console an agent can speak through.
    fn heard() -> Console {
        let mut console = console();
        console.remote.rcon_password = "secret".into();
        console
    }

    fn last(console: &Console) -> String {
        console.shell.panel.output.back().unwrap().text.clone()
    }

    #[test]
    fn chat_mode_sends_messages_as_typed_and_runs_the_rest() {
        let mut console = heard();
        console.submit_local("chat_mode 1");
        assert_eq!(console.shell.panel.editor.text(), "say ");
        console.submit_local(r#"say it's 'this'; "here""#);
        assert_eq!(sent(&mut console), [message(r#"it's 'this'; "here""#)]);
        assert!(sent(&mut console).is_empty(), "sent once");
        console.submit_local("say");
        assert_eq!(sent(&mut console), [message("")], "marks the spot");
        console.submit_local("sv_cheats 1");
        assert!(console.cheats);
        console.submit_local("chat_mode 0; sv_cheats 0");
        assert!(!console.cheats);
        assert_eq!(console.shell.panel.editor.text(), "");
        // Typed by hand it works the same with the mode off.
        console.submit_local("say a; b");
        assert_eq!(sent(&mut console), [message("a; b")]);
    }

    /// The prefix `say ` or `prompt ` changes nothing about it.
    #[test]
    fn without_an_agent_say_is_retails() {
        for mode in ["chat_mode 0", "chat_mode 1", "chat_mode 2"] {
            let mut console = console();
            console.submit_local(mode);
            console.submit_local("say hello");
            assert_eq!(last(&console), "Player: hello");
            assert!(console.execute_player("say key").is_empty());
            assert_eq!(last(&console), "Player: key");
            console.submit_local("say one; echo two");
            assert_eq!(last(&console), "two");
            console.submit_local("say");
            assert!(last(&console).contains("say <text>"));
            assert!(sent(&mut console).is_empty());
        }
    }

    #[test]
    fn only_the_players_own_say_takes_a_snapshot() {
        let mut console = heard();
        let hint = console.resources().localization.text("#HL2RS_AgentUpload");
        assert_eq!(console.execute_player("say"), [message("")]);
        assert_eq!(last(&console), hint);
        console.log("-");
        assert_eq!(
            console.execute_player("say wider door"),
            [message("wider door")]
        );
        assert_eq!(last(&console), "-", "told once");
        // Scripts, startup lines and map logic, then the remote console.
        assert!(console.execute("say script").is_empty());
        assert!(console.submit("say logic").is_empty());
        assert_eq!(last(&console), "Player: logic");
        console.remote.from_rcon = true;
        assert!(console.execute("say done").is_empty());
        assert!(console.execute_player("say_as Codex done").is_empty());
        console.remote.from_rcon = false;
        assert!(sent(&mut console).is_empty());
    }

    #[test]
    fn switching_prefix_preserves_a_draft_and_rejects_invalid_modes() {
        let mut console = console();
        console.submit("chat_mode 1");
        assert_eq!(console.shell.panel.editor.text(), "say ");
        console.shell.panel.editor.insert("draft");
        console.submit("chat_mode 2");
        assert_eq!(console.shell.panel.editor.text(), "say draft");
        console.submit("chat_mode 4");
        console.submit("chat_mode");
        assert_eq!(last(&console), "chat_mode = 2");
        console.submit("incrementvar chat_mode 1 2 1");
        assert_eq!(last(&console), "chat_mode = 1");
        console.submit("chat_mode 3");
        assert_eq!(last(&console), "chat_mode = 2", "an old key");
    }

    #[test]
    fn bound_commands_open_with_an_unsent_prefix() {
        let mut console = heard();
        for (mode, prefix) in [(1, "say "), (2, "prompt "), (3, "prompt ")] {
            let command = format!("chat_mode {mode}; showconsole");
            console.submit(&format!(r#"bind F7 "{command}""#));
            assert_eq!(console.config.keys[&command], "F7");
            console.execute(&command);
            assert!(console.console_open());
            assert_eq!(console.shell.panel.editor.text(), prefix);
            assert!(sent(&mut console).is_empty());
            console.submit("hideconsole");
        }
    }

    /// Typed through the panel: a message goes after the prefill, a command after erasing it.
    #[test]
    fn each_line_starts_with_say_and_messages_are_not_saved() {
        use source_ui::input::{Input, Key};
        let mut console = heard();
        console.toggle();
        let enter = |console: &mut Console, line: &str| {
            console.input(&Input {
                text: line.into(),
                keys: [Key::Enter].into_iter().collect(),
                ..Default::default()
            });
        };
        enter(&mut console, "chat_mode 1");
        enter(&mut console, "hello; there");
        assert_eq!(sent(&mut console), [message("hello; there")]);
        assert_eq!(console.shell.panel.editor.text(), "say ");
        console.shell.panel.editor.kill_to_start();
        enter(&mut console, "chat_mode 0");
        enter(&mut console, "echo hello");
        assert_eq!(
            console.take_changed_history().unwrap(),
            ["chat_mode 1", "chat_mode 0", "echo hello"],
            "a message is not saved"
        );
    }
}
