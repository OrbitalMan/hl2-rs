use super::launch::{self, Run};
use super::{Agent, admit, agent, refusal};
use crate::commands::Request;
use crate::ui_tests::console;
use hl2_ui::console::{Console, Effect};

fn tokens(line: &str) -> Vec<String> {
    source_ui::console::command::tokenize(line)
        .unwrap()
        .remove(0)
}

fn prompted(effects: &[Effect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Extension(value) => match serde_json::from_value(value.clone()) {
                Ok(Request::Prompt(text)) => Some(text),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// What a line asked the host for, submitted by `how`.
fn sent(console: &mut Console, how: impl FnOnce(&mut Console) -> Vec<Effect>) -> Vec<String> {
    let mut effects = how(console);
    effects.extend(console.tick(0.));
    prompted(&effects)
}

#[test]
fn cancel_stops_one_prompt_or_all() {
    let mut console = console();
    let mut asked = |line: &str| {
        let effects = console.submit_local(line);
        let found = effects.iter().find_map(|effect| match effect {
            Effect::Extension(value) => serde_json::from_value(value.clone()).ok(),
            _ => None,
        });
        found.map(|request| match request {
            Request::PromptCancel { all } => all,
            _ => panic!("another request"),
        })
    };
    assert_eq!(asked("prompt_cancel"), Some(false));
    assert_eq!(asked("prompt_cancel all"), Some(true));
    assert_eq!(asked("prompt_cancel b"), None);
}

#[test]
fn only_the_player_starts_a_prompt_and_only_with_an_agent() {
    let mut console = console();
    assert!(
        sent(&mut console, |c| c.submit_local("prompt hello")).is_empty(),
        "no agent"
    );
    console.submit_local("prompt_agent claude");
    assert_eq!(agent(&console), Agent::Claude);
    // Typed: as written, quotes and semicolons too.
    let line = r#"prompt make "this" brick; then $(rm -rf /) `x`"#;
    let typed = sent(&mut console, |c| c.submit_local(line));
    assert_eq!(typed, [r#"make "this" brick; then $(rm -rf /) `x`"#]);
    // It shows as chat does.
    let lines = console.shell.panel.shown_lines().into_iter();
    let said = lines.map(|(_, line)| console.shell.panel.shown_text(line));
    let said: Vec<_> = said
        .filter(|l| l.contains("Player to Claude: make"))
        .collect();
    assert_eq!(said.len(), 1, "once: {said:?}");
    // A bound key.
    let key = sent(&mut console, |c| c.execute_player("prompt add a lamp"));
    assert_eq!(key, ["add a lamp"]);
    // An alias and a wait of the player's stay theirs.
    console.submit_local("alias pp \"wait; prompt later\"");
    assert_eq!(
        sent(&mut console, |c| {
            let mut effects = c.submit_local("pp");
            effects.extend(c.tick(0.1));
            effects
        }),
        ["later"]
    );
    // Scripts, startup lines, map logic (`submit`) and the remote console are refused.
    assert!(sent(&mut console, |c| c.execute("prompt x")).is_empty());
    assert!(sent(&mut console, |c| c.submit("prompt x")).is_empty());
    assert!(
        sent(&mut console, |c| {
            c.remote.from_rcon = true;
            let effects = c.execute_player("prompt x");
            c.remote.from_rcon = false;
            effects
        })
        .is_empty()
    );
}

#[test]
fn a_script_run_by_the_player_cannot_prompt() {
    let mut console = console();
    console.submit_local("prompt_agent claude");
    let effects = console.submit_local("exec paid");
    assert!(effects.iter().any(|e| matches!(e, Effect::Exec { .. })));
    let ran = console.complete_exec(hl2_ui::console::ExecRead::Ok("prompt x".into()));
    assert!(prompted(&ran).is_empty());
}

#[test]
fn commands_that_end_the_game_or_get_around_the_list_are_refused() {
    let alias = |name: &str| name == "mine";
    for line in [
        "quit",
        "QUIT",
        "exec a",
        "bind k quit",
        "alias a quit",
        "rcon_password x",
        "sv_rcon_log 0",
        "prompt again",
        "prompt_agent none",
        "gamemenucommand quit",
        "on_map_loaded quit",
        "wait 10",
        "toggle prompt_max_commands 1 2",
        "incrementvar hostport 1 2 1",
        "ent_fire x Command quit",
        "mine",
    ] {
        assert!(refusal(&tokens(line), alias).is_some(), "{line}");
    }
    for line in [
        "sv_cheats 1",
        "give weapon_smg1",
        "ent_create npc_citizen",
        "brush_paint look all brick/brickwall001a",
        "map_ext status",
        "ent_fire door Open",
    ] {
        assert!(refusal(&tokens(line), alias).is_none(), "{line}");
    }
}

#[test]
fn the_request_is_one_argument_and_the_token_is_not_in_the_command_line() {
    let run = Run {
        url: "http://127.0.0.1:1/mcp",
        token: "secret",
        instruction: "fixed",
        message: r#"--tools "x"; $(y)"#,
        model: None,
    };
    let folder = std::path::Path::new("folder");
    for agent in [Agent::Claude, Agent::Opencode, Agent::Gemini, Agent::Agy] {
        let launch = launch::launch(agent, &run, folder).unwrap();
        if agent == Agent::Agy {
            assert_eq!(launch.args.last().unwrap(), r#"--print=--tools "x"; $(y)"#);
        } else {
            assert_eq!(launch.args.last().unwrap(), r#"--tools "x"; $(y)"#);
            assert_eq!(launch.args[launch.args.len() - 2], "--");
        }
        assert!(
            launch
                .args
                .iter()
                .all(|a| !a.to_string_lossy().contains("secret"))
        );
        if agent == Agent::Opencode {
            // Without a pinned model opencode falls back to the player's default provider,
            // which may be one that needs an API key.
            let pair = |flag: &str| {
                launch
                    .args
                    .windows(2)
                    .find(|w| w[0] == flag)
                    .map(|w| w[1].to_string_lossy().into_owned())
            };
            assert_eq!(
                pair("--model").as_deref(),
                Some("opencode/muse-ember-1.1-free")
            );
            assert_eq!(pair("--variant").as_deref(), Some("medium"));
        }
    }
    assert!(launch::launch(Agent::None, &run, folder).is_none());
    // A model chosen with prompt_agent reaches the command line.
    let chosen = Run {
        model: Some(("anthropic/claude-sonnet-4", "high")),
        ..run
    };
    let launch = launch::launch(Agent::Opencode, &chosen, folder).unwrap();
    let pair = |flag: &str| {
        launch
            .args
            .windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].to_string_lossy().into_owned())
    };
    assert_eq!(
        pair("--model").as_deref(),
        Some("anthropic/claude-sonnet-4")
    );
    assert_eq!(pair("--variant").as_deref(), Some("high"));
}

#[test]
fn prompt_agent_takes_a_model_and_effort_for_opencode_only() {
    use super::opencode_model;
    let mut console = console();
    let shown = |console: &Console| {
        let lines = console.shell.panel.shown_lines().into_iter();
        lines
            .map(|(_, line)| console.shell.panel.shown_text(line))
            .filter(|l| l.contains("prompt_agent ="))
            .last()
            .unwrap_or_default()
    };
    // Bare opencode keeps the defaults.
    console.submit_local("prompt_agent opencode");
    assert_eq!(agent(&console), Agent::Opencode);
    assert_eq!(
        opencode_model(&console),
        ("opencode/muse-ember-1.1-free".into(), "medium".into())
    );
    assert!(shown(&console).contains("opencode/muse-ember-1.1-free medium"));
    // Muse at high; then a bare name and a full provider/model.
    console.submit_local("prompt_agent opencode muse high");
    assert_eq!(
        opencode_model(&console),
        ("opencode/muse-ember-1.1-free".into(), "high".into())
    );
    console.submit_local("prompt_agent opencode gpt-5");
    assert_eq!(opencode_model(&console).0, "opencode/gpt-5");
    assert_eq!(opencode_model(&console).1, "high", "variant kept");
    console.submit_local("prompt_agent anthropic/claude-sonnet-4 low");
    assert_eq!(
        agent(&console),
        Agent::Opencode,
        "an unknown agent word is a usage error"
    );
    console.submit_local("prompt_agent opencode anthropic/claude-sonnet-4 low");
    assert_eq!(
        opencode_model(&console),
        ("anthropic/claude-sonnet-4".into(), "low".into())
    );
    // Another agent with a model is refused and changes nothing.
    console.submit_local("prompt_agent claude sonnet");
    assert_eq!(agent(&console), Agent::Opencode);
    assert_eq!(opencode_model(&console).0, "anthropic/claude-sonnet-4");
    // Default resets both.
    console.submit_local("prompt_agent opencode default");
    assert_eq!(
        opencode_model(&console),
        ("opencode/muse-ember-1.1-free".into(), "medium".into())
    );
    console.submit_local("prompt_agent opencode default high");
    assert_eq!(
        opencode_model(&console),
        ("opencode/muse-ember-1.1-free".into(), "high".into())
    );
}

#[test]
fn a_provider_error_shows_before_the_agent_ends() {
    use super::launch::{early_error, error_detail};
    // OpenCode logs a failed stream at once, then retries silently without ending or
    // printing an event: the request must fail with that error, not at its time limit.
    let log = "timestamp=2026-12-31T15:12:26.302Z level=ERROR run=x message=\"stream error\" \
        error.error=\"AI_APICallError: Free usage limit reached.\"";
    assert_eq!(
        early_error(Agent::Opencode, "", log).as_deref(),
        Some("AI_APICallError: Free usage limit reached.")
    );
    assert_eq!(
        error_detail(Agent::Opencode, "", log),
        "AI_APICallError: Free usage limit reached."
    );
    // An error event on stdout counts too, and ordinary partial output does not.
    let event = r#"{"type":"error","error":{"message":"nope"}}"#;
    assert!(early_error(Agent::Opencode, event, "").is_some());
    let text = r#"{"type":"text","part":{"text":"working"}}"#;
    assert!(early_error(Agent::Opencode, text, "").is_none());
    let claude = r#"{"type":"result","is_error":true,"result":"Not signed in"}"#;
    assert_eq!(
        early_error(Agent::Claude, claude, "").as_deref(),
        Some("Not signed in")
    );
    assert!(early_error(Agent::Claude, text, "").is_none());
    // A line whose quote has not arrived yet (the live buffer's tail) must not hide
    // the complete error line after it.
    let mixed = "timestamp=x error.error=\"cut off\ntimestamp=y error.error=\"later\"";
    assert_eq!(
        early_error(Agent::Opencode, "", mixed).as_deref(),
        Some("later")
    );
}

#[test]
fn the_answer_is_read_from_what_each_agent_prints() {
    let claude = r#"{"type":"result","is_error":false,"result":"Done."}"#;
    assert_eq!(launch::answer(Agent::Claude, claude), Ok("Done.".into()));
    let failed = r#"{"is_error":true,"result":"Not signed in"}"#;
    assert_eq!(
        launch::answer(Agent::Claude, failed),
        Err("Not signed in".into())
    );
    let open = "{\"type\":\"text\",\"part\":{\"text\":\"first\"}}\n{\"type\":\"text\",\"part\":{\"text\":\"last\"}}";
    assert_eq!(launch::answer(Agent::Opencode, open), Ok("last".into()));
    let gemini = "{\n  \"response\": \"All set!\",\n  \"stats\": {}\n}";
    assert_eq!(launch::answer(Agent::Gemini, gemini), Ok("All set!".into()));
    let gemini_err = r#"{"error":{"message":"Quota exceeded"}}"#;
    assert_eq!(
        launch::answer(Agent::Gemini, gemini_err),
        Err("Quota exceeded".into())
    );
    let agy_ok = r#"{"result":"Portal core ready."}"#;
    assert_eq!(
        launch::answer(Agent::Agy, agy_ok),
        Ok("Portal core ready.".into())
    );
    let agy_err = r#"{"is_error":true,"result":"Not authenticated"}"#;
    assert_eq!(
        launch::answer(Agent::Agy, agy_err),
        Err("Not authenticated".into())
    );
    assert!(launch::answer(Agent::Claude, "").is_err());
}

#[test]
fn a_line_runs_whole_or_not_at_all_and_within_the_limit() {
    let none = |_: &str| false;
    assert_eq!(admit("god; echo \"a;b\"", 2, none).unwrap().len(), 2);
    assert!(admit("god; quit", 9, none).is_err());
    assert!(admit("god; echo", 1, none).is_err());
}
