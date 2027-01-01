//! What the player says without an agent session (`crate::messages`): an installed command line
//! agent carries out one request with console commands. This is the portable part: the commands,
//! who may start one, what the agent may not run, how each agent is started ([`launch`]) and the protocol its tools speak ([`mcp`]).
//! `crate::bevy::prompt` runs it in the game.
use crate::commands::{Host, Request};
use hl2_ui::console::commands::{Spec, command};
use hl2_ui::console::{Console, Effect};
use source_ui::console::command::Arg;
use source_ui::console::panel::Level;

pub(crate) mod backlog;
pub mod launch;
pub(crate) mod line;
pub mod mcp;

pub const COMMAND: &str = "prompt";
const AGENT_SETTING: &str = "prompt_agent";
const MODEL_SETTING: &str = "prompt_opencode_model";
const VARIANT_SETTING: &str = "prompt_opencode_variant";
const TIME_SETTING: &str = "prompt_time_limit";
const COUNT_SETTING: &str = "prompt_max_commands";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    #[default]
    None,
    Claude,
    Opencode,
    Gemini,
    Agy,
}

impl Agent {
    const ALL: [Self; 5] = [
        Self::None,
        Self::Claude,
        Self::Opencode,
        Self::Gemini,
        Self::Agy,
    ];

    /// What `prompt_agent` takes, the program's name and the speaker of its answers.
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Claude => "claude",
            Self::Opencode => "opencode",
            Self::Gemini => "gemini",
            Self::Agy => "agy",
        }
    }

    pub const fn speaker(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Claude => "Claude",
            Self::Opencode => "OpenCode",
            Self::Gemini => "Gemini",
            Self::Agy => "Agy",
        }
    }
}

/// How long one request may take and how many commands it may run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub seconds: u64,
    pub commands: u32,
}

pub fn agent(console: &Console) -> Agent {
    let stored = console.config.extensions.f32(AGENT_SETTING).unwrap_or(0.);
    let found = Agent::ALL.get(stored as usize);
    found.copied().unwrap_or_default()
}

/// OpenCode's stored model and effort variant, or the defaults when unset or unusable.
pub fn opencode_model(console: &Console) -> (String, String) {
    let stored = &console.config.extensions;
    let model = stored
        .string(MODEL_SETTING)
        .and_then(resolve_model)
        .unwrap_or_else(|| launch::DEFAULT_MODEL.to_owned());
    let variant = stored
        .string(VARIANT_SETTING)
        .filter(|v| valid_variant(v))
        .unwrap_or(launch::DEFAULT_VARIANT)
        .to_owned();
    (model, variant)
}

/// A model as typed after `prompt_agent opencode`: `muse`, a bare name under OpenCode's own
/// provider, or a full `provider/model`. `None` for a token that is not a model name.
fn resolve_model(token: &str) -> Option<String> {
    if token.eq_ignore_ascii_case("muse") || token.eq_ignore_ascii_case("default") {
        return Some(launch::DEFAULT_MODEL.to_owned());
    }
    if token.is_empty()
        || token.starts_with('-')
        || !token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
    {
        return None;
    }
    Some(if token.contains('/') {
        token.to_owned()
    } else {
        format!("opencode/{token}")
    })
}

fn valid_variant(token: &str) -> bool {
    !token.is_empty()
        && !token.starts_with('-')
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
}

pub fn limits(console: &Console) -> Limits {
    let stored = |key, default: f32| console.config.extensions.f32(key).unwrap_or(default);
    Limits {
        seconds: stored(TIME_SETTING, 600.).max(1.) as u64,
        commands: stored(COUNT_SETTING, 200.).max(0.) as u32,
    }
}

/// Commands the agent may not run: they end the game, outlast the request, get around this
/// list or write files. `prompt*` and `sv_rcon_*` go by their prefix.
const DENIED: [&str; 25] = [
    "quit",
    "exit",
    "debug_quit",
    "disconnect",
    "gamemenucommand",
    "exec",
    "alias",
    "bind",
    "bindtoggle",
    "unbind",
    "unbindall",
    "wait",
    "on_map_loaded",
    "objectives",
    "agent_rcon",
    "agent_session",
    "report",
    "rcon_password",
    "hostport",
    "ip",
    "con_logfile",
    "chat_mode",
    "map_background",
    "startupmenu",
    "playvideo_exitcommand",
];

fn denied_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    DENIED.contains(&name.as_str()) || name.starts_with("prompt") || name.starts_with("sv_rcon_")
}

/// Why the agent may not run this command (its name, then its arguments), if it may not.
/// `alias` says whether the player defined an alias of a name.
pub fn refusal(tokens: &[String], alias: impl Fn(&str) -> bool) -> Option<String> {
    let name = tokens.first()?;
    let argument = |i: usize| tokens.get(i).map(String::as_str).unwrap_or_default();
    let through = |i: usize| denied_name(argument(i));
    let blocked = denied_name(name)
        || alias(name)
        // They set a cvar by name.
        || (["toggle", "incrementvar"].iter().any(|v| name.eq_ignore_ascii_case(v)) && through(1))
        // `point_clientcommand` would run its parameter as a console line.
        || (name.eq_ignore_ascii_case("ent_fire") && argument(2).eq_ignore_ascii_case("command"));
    blocked.then(|| format!("Refused: `{name}` is not allowed from a prompt."))
}

/// The commands of a line from the agent, if it may run all of them and has `left` to spend.
pub fn admit(
    line: &str,
    left: u32,
    alias: impl Fn(&str) -> bool,
) -> Result<Vec<Vec<String>>, String> {
    let commands = source_ui::console::command::tokenize(line)?;
    if let Some(error) = commands.iter().find_map(|tokens| refusal(tokens, &alias)) {
        return Err(error);
    }
    if commands.len() > left as usize {
        return Err("The limit on commands is reached: answer the player now.".into());
    }
    Ok(commands)
}

/// Asks the host to have the chosen agent carry `text` out; `None` without one or without text.
pub(crate) fn request(console: &mut Console, text: &str) -> Option<Effect> {
    let agent = agent(console);
    if agent == Agent::None || text.is_empty() {
        return None;
    }
    // Shown as chat is; the console keeps the line for this run only.
    let line = crate::messages::request_line(agent.speaker(), text);
    console.print(Level::ChatLocal, line);
    Some(<Console as Host>::effect(Request::Prompt(text.to_owned())))
}

/// `prompt`, the other name of `say`; from elsewhere than the player it is refused.
pub(crate) fn say(console: &mut Console, text: &str) -> Option<Effect> {
    if !console.from_player() {
        let line = console.resources().localization.text("#HL2RS_Prompt_Local");
        console.log(line);
        return None;
    }
    let sent = crate::messages::send(console, text);
    if sent.is_none() {
        crate::messages::unheard(console, text);
    }
    sent
}

pub const SPECS: [Spec; 5] = [
    command(
        COMMAND,
        "prompt <text>: the same as say: the agent session that follows the game gets it, else the agent of prompt_agent does it with console commands",
        &[Arg::Free],
        |console, spec, args| {
            if args.is_empty() {
                return Err(spec.usage());
            }
            Ok(say(console, &args.join(" ")))
        },
    ),
    command(
        "prompt_cancel",
        "prompt_cancel [all]: stop the running prompt; the next one that waits starts, or with all none does",
        &[Arg::Values(&["all"])],
        |_, spec, args| {
            let all = match args {
                [] => false,
                [all] if all.eq_ignore_ascii_case("all") => true,
                _ => return Err(spec.usage()),
            };
            Ok(Some(<Console as Host>::effect(Request::PromptCancel {
                all,
            })))
        },
    ),
    command(
        AGENT_SETTING,
        "prompt_agent <none|claude|opencode|gemini|agy> [model [variant]]: the installed program that carries out prompt; for opencode, model is muse, a bare name, or provider/model, and variant its effort (default muse medium)",
        &[Arg::Free],
        |console, spec, args| match args {
            [] => {
                shown(console);
                Ok(None)
            }
            [name, rest @ ..] => {
                let index = Agent::ALL
                    .iter()
                    .position(|a| a.name().eq_ignore_ascii_case(name))
                    .ok_or_else(|| spec.usage())?;
                let chosen = Agent::ALL[index];
                let usage = || spec.usage();
                // Resolve everything before storing anything.
                let model = match (chosen, rest) {
                    (_, []) => None,
                    (Agent::Opencode, [model]) if model.eq_ignore_ascii_case("default") => Some((
                        launch::DEFAULT_MODEL.to_owned(),
                        launch::DEFAULT_VARIANT.to_owned(),
                    )),
                    (Agent::Opencode, [token]) => {
                        Some((resolve_model(token).ok_or_else(usage)?, String::new()))
                    }
                    (Agent::Opencode, [token, variant]) if valid_variant(variant) => Some((
                        resolve_model(token).ok_or_else(usage)?,
                        variant.to_ascii_lowercase(),
                    )),
                    _ => return Err(usage()),
                };
                store(console, AGENT_SETTING, index as f32)?;
                if let Some((model, variant)) = model {
                    store_string(console, MODEL_SETTING, &model)?;
                    if !variant.is_empty() {
                        store_string(console, VARIANT_SETTING, &variant)?;
                    }
                }
                shown(console);
                Ok(None)
            }
        },
    ),
    command(
        TIME_SETTING,
        "prompt_time_limit <seconds>: how long a prompt may take",
        &[Arg::Free],
        |console, spec, args| {
            number(console, spec, args, TIME_SETTING)?;
            console.log(format!("{TIME_SETTING} = {}", limits(console).seconds));
            Ok(None)
        },
    ),
    command(
        COUNT_SETTING,
        "prompt_max_commands <count>: how many commands a prompt may run",
        &[Arg::Free],
        |console, spec, args| {
            number(console, spec, args, COUNT_SETTING)?;
            console.log(format!("{COUNT_SETTING} = {}", limits(console).commands));
            Ok(None)
        },
    ),
];

fn number(
    console: &mut Console,
    spec: &Spec,
    args: &[String],
    key: &'static str,
) -> Result<(), String> {
    let Some(value) = args.first() else {
        return Ok(());
    };
    let value = value.parse::<u32>().map_err(|_| spec.usage())?;
    store(console, key, value as f32)
}

/// The chosen agent as the console lines show it.
fn shown(console: &mut Console) {
    let chosen = agent(console);
    if chosen == Agent::Opencode {
        let (model, variant) = opencode_model(console);
        console.log(format!(
            "{AGENT_SETTING} = {} {model} {variant}",
            chosen.name()
        ));
    } else {
        console.log(format!("{AGENT_SETTING} = {}", chosen.name()));
    }
}

/// [`store`] for a string setting.
fn store_string(console: &mut Console, key: &'static str, value: &str) -> Result<(), String> {
    console.config.extensions.set_string(key, value);
    console
        .options
        .sync_extension_string(|config| &mut config.extensions, key, value);
    let _ = console.config.save();
    Ok(())
}

/// Settings of the player, not of the agent: only they may change them.
fn store(console: &mut Console, key: &'static str, value: f32) -> Result<(), String> {
    console.config.extensions.set_f32(key, value);
    console
        .options
        .sync_extension_number(|config| &mut config.extensions, key, value);
    let _ = console.config.save();
    Ok(())
}

#[cfg(test)]
mod tests;
