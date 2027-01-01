//! How each agent is started for one request and how its answer is read. Both get one MCP
//! server, the game's own, and nothing else: no file, shell or web tools.
use super::Agent;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The MCP server's name, which starts the tool names the agents see.
pub const SERVER: &str = "hl2";
/// OpenCode's model when the player has not chosen one: a free model, so no API key is needed.
pub const DEFAULT_MODEL: &str = "opencode/muse-ember-1.1-free";
pub const DEFAULT_VARIANT: &str = "medium";

/// What one run needs.
pub struct Run<'a> {
    pub url: &'a str,
    pub token: &'a str,
    /// The fixed instruction and the commands of this game.
    pub instruction: &'a str,
    /// The player's words and what they were looking at.
    pub message: &'a str,
    /// OpenCode's model and effort variant; other agents ignore it.
    pub model: Option<(&'a str, &'a str)>,
}

pub struct Launch {
    pub args: Vec<OsString>,
    pub env: Vec<(&'static str, String)>,
    /// Files to write before the start, readable by the player alone (one holds the token),
    /// and to remove after.
    pub files: Vec<(PathBuf, String)>,
}

fn bearer(token: &str) -> serde_json::Value {
    serde_json::json!({ "Authorization": format!("Bearer {token}") })
}

/// The command line for `agent`, whose working folder is `folder`. The request is one argument.
pub fn launch(agent: Agent, run: &Run<'_>, folder: &Path) -> Option<Launch> {
    match agent {
        Agent::None => None,
        Agent::Claude => Some(claude(run, folder)),
        Agent::Opencode => Some(opencode(run)),
        Agent::Gemini => Some(gemini(run, folder)),
        Agent::Agy => Some(agy(run, folder)),
    }
}

fn claude(run: &Run<'_>, folder: &Path) -> Launch {
    let path = folder.join("mcp.json");
    let server = serde_json::json!({
        "type": "http", "url": run.url, "headers": bearer(run.token)
    });
    let config = serde_json::json!({ "mcpServers": { SERVER: server } }).to_string();
    let mut args: Vec<OsString> = [
        "-p",
        "--output-format",
        "json",
        // No built-in tools at all, and no server but ours.
        "--tools",
        "",
        "--strict-mcp-config",
        "--allowedTools",
        "mcp__hl2__console,mcp__hl2__look,mcp__hl2__files,mcp__hl2__read_file,mcp__hl2__edit_file",
        "--permission-mode",
        "dontAsk",
        "--no-session-persistence",
        "--setting-sources",
        "",
        "--disable-slash-commands",
        "--system-prompt-file",
    ]
    .map(OsString::from)
    .into();
    // In a file: with the request it would pass Windows' limit on a command line.
    let system = folder.join("instruction.md");
    args.push(system.clone().into());
    args.push("--mcp-config".into());
    args.push(path.clone().into());
    // Variadic options end here: the request is an argument however it starts.
    args.push("--".into());
    args.push(run.message.into());
    Launch {
        args,
        env: Vec::new(),
        files: vec![(path, config), (system, run.instruction.to_owned())],
    }
}

fn opencode(run: &Run<'_>) -> Launch {
    let permission = serde_json::json!({
        "*": "deny", "hl2_console": "allow", "hl2_look": "allow",
        "hl2_files": "allow", "hl2_read_file": "allow", "hl2_edit_file": "allow"
    });
    let config = serde_json::json!({
        "mcp": { SERVER: {
            "type": "remote", "url": run.url, "enabled": true, "oauth": false,
            "headers": bearer(run.token)
        } },
        "permission": permission,
        "agent": { SERVER: { "mode": "primary", "prompt": run.instruction, "permission": permission } }
    });
    // Pinned: without a model, opencode uses the player's default provider and model, which may
    // need an API key the default free model does not.
    let (model, variant) = run.model.unwrap_or((DEFAULT_MODEL, DEFAULT_VARIANT));
    let args = [
        "run",
        "--format",
        "json",
        "--pure",
        // Logs go to stderr: a provider stream error is logged there within a second, while
        // the run then retries silently for minutes without printing or ending. The game
        // reads that error live (early_error) instead of waiting it out.
        "--print-logs",
        "--agent",
        SERVER,
        "--title",
        SERVER,
        "--model",
        model,
        "--variant",
        variant,
        "--",
    ];
    let mut args: Vec<OsString> = args.map(OsString::from).into();
    args.push(run.message.into());
    Launch {
        args,
        env: vec![("OPENCODE_CONFIG_CONTENT", config.to_string())],
        files: Vec::new(),
    }
}

fn gemini(run: &Run<'_>, folder: &Path) -> Launch {
    let settings_path = folder
        .join(format!(".{}", Agent::Gemini.name()))
        .join("settings.json");
    let system_path = folder.join("GEMINI.md");
    let config = serde_json::json!({
        "mcpServers": {
            SERVER: {
                "httpUrl": run.url,
                "headers": bearer(run.token),
                "trust": true
            }
        },
        "tools": { "core": [] }
    })
    .to_string();
    let mut args: Vec<OsString> = [
        "-p",
        "--output-format",
        "json",
        "--approval-mode",
        "yolo",
        "--allowed-mcp-server-names",
        SERVER,
        "--",
    ]
    .map(OsString::from)
    .into();
    args.push(run.message.into());
    Launch {
        args,
        env: vec![(
            "GEMINI_SYSTEM_MD",
            system_path.to_string_lossy().into_owned(),
        )],
        files: vec![
            (settings_path, config),
            (system_path, run.instruction.to_owned()),
        ],
    }
}

fn agy(run: &Run<'_>, folder: &Path) -> Launch {
    let mcp_path = folder.join(".agents").join("mcp_config.json");
    let agents_md = folder.join("AGENTS.md");
    let config = serde_json::json!({
        "mcpServers": {
            SERVER: {
                "url": run.url,
                "headers": bearer(run.token)
            }
        }
    })
    .to_string();
    let mut args: Vec<OsString> = [
        "--output-format",
        "json",
        "--dangerously-skip-permissions",
        "--disable-slash-commands",
    ]
    .map(OsString::from)
    .into();
    // Attach the prompt to `--print=` so messages starting with `-` are never parsed as flags.
    args.push(format!("--print={}", run.message).into());
    Launch {
        args,
        env: Vec::new(),
        files: vec![(mcp_path, config), (agents_md, run.instruction.to_owned())],
    }
}

/// A provider error already visible in what the agent printed or logged, before it ends.
/// OpenCode logs a failed stream at once and then retries silently without printing or
/// ending, so waiting for the end would sit at "thinking" until the request's time limit.
pub fn early_error(agent: Agent, printed: &str, errors: &str) -> Option<String> {
    if agent == Agent::Opencode {
        for line in errors.lines() {
            if let Some(at) = line.find("error.error=\"") {
                let rest = &line[at + "error.error=\"".len()..];
                // An unterminated line (the buffer's live tail) hides no error yet; keep
                // scanning the lines after it instead of giving up on all of them.
                let Some(end) = rest.rfind('"') else { continue };
                let text = rest[..end].replace("\\\"", "\"").replace("\\\\", "\\");
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }
    for line in printed.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let found = match agent {
            Agent::Claude => (value["is_error"].as_bool() == Some(true))
                .then(|| value["result"].as_str().map(str::to_owned))
                .flatten(),
            Agent::Gemini | Agent::Agy => json_error(&value),
            Agent::Opencode => (value["type"] == "error")
                .then(|| value["error"].to_string())
                .filter(|text| text != "null"),
            _ => None,
        };
        if let Some(text) = found {
            return Some(text);
        }
    }
    None
}

/// What to append to a failure: the provider's own error where one can be found, else the
/// agent's stderr without OpenCode's log lines.
pub fn error_detail(agent: Agent, printed: &str, errors: &str) -> String {
    if let Some(text) = early_error(agent, printed, errors) {
        return text;
    }
    if agent == Agent::Opencode {
        return errors
            .lines()
            .rfind(|line| !line.starts_with("timestamp="))
            .unwrap_or_default()
            .trim()
            .to_owned();
    }
    errors.trim().to_owned()
}

/// The agent's last answer in what it printed, or why there is none.
pub fn answer(agent: Agent, output: &str) -> Result<String, String> {
    if matches!(agent, Agent::Gemini | Agent::Agy)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(output.trim())
    {
        return extract_json_answer(&value);
    }
    let lines = output
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok());
    let mut text = None;
    let mut error = None;
    for value in lines {
        match agent {
            Agent::Claude => {
                if let Some(result) = value["result"].as_str() {
                    let failed = value["is_error"].as_bool() == Some(true);
                    *(if failed { &mut error } else { &mut text }) = Some(result.to_owned());
                }
            }
            Agent::Gemini | Agent::Agy => {
                if let Ok(found) = extract_json_answer(&value) {
                    text = Some(found);
                } else if let Some(err) = json_error(&value) {
                    error = Some(err);
                }
            }
            _ => {
                if value["type"] == "text"
                    && let Some(part) = value["part"]["text"].as_str()
                {
                    text = Some(part.to_owned());
                }
                if value["type"] == "error" {
                    error = Some(value["error"].to_string());
                }
            }
        }
    }
    match (text, error) {
        (_, Some(error)) => Err(error),
        (Some(text), None) => Ok(text),
        (None, None) => Err("no answer".into()),
    }
}

fn json_error(value: &serde_json::Value) -> Option<String> {
    if value["is_error"].as_bool() == Some(true)
        && let Some(msg) = value["result"]
            .as_str()
            .or_else(|| value["response"].as_str())
    {
        return Some(msg.to_owned());
    }
    match &value["error"] {
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        serde_json::Value::Object(map) => map
            .get("message")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .or_else(|| Some(value["error"].to_string())),
        _ => None,
    }
}

fn extract_json_answer(value: &serde_json::Value) -> Result<String, String> {
    if let Some(err) = json_error(value) {
        return Err(err);
    }
    value["response"]
        .as_str()
        .or_else(|| value["result"].as_str())
        .or_else(|| value["text"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| "no answer".into())
}

/// The program of `agent`: on the search path, else where its installer puts it.
pub fn program(agent: Agent, path: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let file = format!("{}{}", agent.name(), std::env::consts::EXE_SUFFIX);
    let mut folders: Vec<PathBuf> = path
        .as_deref()
        .map(|path| std::env::split_paths(path).collect())
        .unwrap_or_default();
    if let Some(home) = home.map(PathBuf::from) {
        folders.push(home.join(".local/bin"));
        folders.push(home.join(".opencode/bin"));
        folders.push(home.join(".antigravity/antigravity/bin"));
    }
    #[cfg(target_os = "macos")]
    if agent == Agent::Agy {
        folders.push(PathBuf::from("/Applications/Gemini.app/Contents/Helpers"));
    }
    folders
        .iter()
        .map(|folder| folder.join(&file))
        .find(|p| p.is_file())
}
