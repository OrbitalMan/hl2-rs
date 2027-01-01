//! The console's `say ` prefix.
//! What follows it is sent as typed, before command tokenization, and stays out of the saved
//! history; a line with the prefix erased is a command.
use crate::{messages, prompt, report};
use hl2_ui::console::Console;
use hl2_ui::extensions::{Extensions, LocalSubmit};

const OWNER: &str = "hl2-debug";
/// Owner of the submission handler and prefix of each mode.
const MODES: [(&str, &str); 2] = [(OWNER, ""), ("hl2-debug chat", "say ")];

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
    // Without a text it is a command, which tells its usage.
    if let Some(effect) = report::typed(line).and_then(report::effect) {
        console.defer(effect);
        return true;
    }
    let Some(text) = messages::typed(line) else {
        return false;
    };
    // `prompt` answers for itself when no agent is there; `say` is then an ordinary command.
    let answers = !text.is_empty() && !messages::is_say(line);
    let effect = if answers {
        prompt::say(console, text)
    } else {
        messages::send(console, text)
    };
    let sent = effect.is_some();
    if let Some(effect) = effect {
        console.defer(effect);
    }
    sent || answers
}

#[cfg(test)]
mod tests {
    use crate::commands::Request;
    use crate::ui_tests::console;
    use hl2_ui::console::{Console, Effect};

    fn message(text: &str) -> Effect {
        let (to, text) = ("Claude".into(), text.into());
        Effect::Extension(serde_json::to_value(Request::AgentMessage { to, text }).unwrap())
    }

    /// What the host is asked for with the next tick.
    fn sent(console: &mut Console) -> Vec<Effect> {
        let effects = console.tick(0.);
        let ours = |e: &Effect| matches!(e, Effect::Extension(_));
        effects.into_iter().filter(ours).collect()
    }

    /// A console an agent session follows.
    fn heard() -> Console {
        let mut console = console();
        console.remote.from_rcon = true;
        console.execute("agent_session 600 Claude");
        console.remote.from_rcon = false;
        console
    }

    fn last(console: &Console) -> String {
        console.shell.panel.output.back().unwrap().text.clone()
    }

    fn last_two(console: &Console) -> [String; 2] {
        let mut lines = console.shell.panel.output.iter().rev();
        let mut next = || lines.next().unwrap().text.clone();
        let last = next();
        [next(), last]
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

    #[test]
    fn without_an_agent_say_is_retails() {
        for mode in ["chat_mode 0", "chat_mode 1"] {
            let mut console = console();
            console.submit_local(mode);
            console.submit_local("say hello");
            let setup = console.resources().localization.text("#HL2RS_Prompt_Setup");
            assert_eq!(last_two(&console), ["Player: hello", &setup]);
            assert!(console.execute_player("say key").is_empty());
            assert_eq!(last_two(&console), ["Player: key", &setup]);
            // Nobody to warn: a script.
            console.execute("say script");
            assert_eq!(last(&console), "Player: script");
            console.submit_local("say one; echo two");
            assert_eq!(last(&console), "two");
            console.submit_local("say");
            assert!(last(&console).contains("say <text>"));
            console.submit_local("prompt one; echo two");
            assert_eq!(last_two(&console), ["Player: one; echo two", &setup]);
            assert!(sent(&mut console).is_empty());
        }
    }

    #[test]
    fn say_goes_to_the_session_else_to_the_chosen_agent() {
        for line in ["say a; b", "prompt a; b"] {
            let mut console = heard();
            console.submit_local("prompt_agent opencode");
            console.submit_local(line);
            assert_eq!(sent(&mut console), [message("a; b")]);
            console.remote.from_rcon = true;
            console.execute("agent_session 0");
            console.remote.from_rcon = false;
            console.submit_local(line);
            assert_eq!(last(&console), "Player to OpenCode: a; b");
            let request = serde_json::to_value(Request::Prompt("a; b".into())).unwrap();
            assert_eq!(sent(&mut console), [Effect::Extension(request)]);
            console.submit_local("say");
            assert!(sent(&mut console).is_empty(), "nothing to do");
            // Never from a script: it costs money.
            assert!(console.execute("say x").is_empty());
            assert_eq!(last(&console), "Player: x");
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
        console.submit("chat_mode 0");
        assert_eq!(console.shell.panel.editor.text(), "say draft");
        console.submit("chat_mode 2");
        console.submit("chat_mode");
        assert_eq!(last(&console), "chat_mode = 0");
    }

    #[test]
    fn bound_commands_open_with_an_unsent_prefix() {
        let mut console = heard();
        let command = "chat_mode 1; showconsole";
        console.submit(&format!(r#"bind F7 "{command}""#));
        assert_eq!(console.config.keys[command], "F7");
        console.execute(command);
        assert!(console.console_open());
        assert_eq!(console.shell.panel.editor.text(), "say ");
        assert!(sent(&mut console).is_empty());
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
