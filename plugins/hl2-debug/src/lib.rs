//! Optional hl2-debug extension; portable policy and separately enabled Bevy integration.
pub mod agent;
#[cfg(feature = "bevy")]
pub mod bevy;
mod build_info;
mod chat_mode;
pub mod commands;
pub mod console_editing;
pub mod drone;
mod gameplay_console;
pub mod geometry;
mod local_time;
pub mod messages;
pub mod objectives;
pub mod overlay;
pub mod perf_record;
pub mod prompt;
pub mod report;
mod session;
pub mod shortcuts;
pub mod spawn;
pub mod spawn_panel;
pub mod standard_background;
pub mod viewmodel;
/// Additional default bindings installed only by the debug feature.
/// `debug_quit` exits at once.
pub const DEFAULT_BINDINGS: &[(&str, &str)] = &[
    (shortcuts::OVERLAY, "F1"),
    (shortcuts::NOCLIP, "F2"),
    (shortcuts::LOADOUT, "F3"),
    (shortcuts::SPAWN_MENU, "F4"),
    ("debug_quit", "F10"),
];

/// Earlier builds saved a `push` binding (a G-key prop shove) that no longer exists.
fn drop_retired_bindings(console: &mut hl2_ui::console::Console) {
    console.config.keys.remove("push");
}

pub fn register(extensions: &mut hl2_ui::extensions::Extensions) -> Result<(), String> {
    extensions.localization.extend([
        ("HL2RS_AgentThinking", "Thinking..."),
        ("HL2RS_AgentWaiting", "Still waiting for a reply..."),
        (
            "HL2RS_AgentRconLocal",
            "Run agent_rcon in the local developer console.",
        ),
        ("HL2RS_AgentRconReady", "Agent session ready on"),
        ("HL2RS_AgentRconFailed", "Could not enable agent session"),
        ("HL2RS_Report_Saved", "Report saved:"),
        ("HL2RS_Report_Failed", "The report could not be saved:"),
        ("HL2RS_Console_ReverseSearch", "reverse-i-search"),
        (
            "HL2RS_Prompt_Setup",
            "No agent got this. Choose an installed one to answer: prompt_agent claude, opencode, gemini, or agy. Or start a session with one.",
        ),
        (
            "HL2RS_Prompt_Local",
            "prompt runs only from the local console or a key you bound.",
        ),
        (
            "HL2RS_Prompt_Busy",
            "Too many prompts wait already; this one was not taken. prompt_cancel all drops them.",
        ),
        (
            "HL2RS_Prompt_Queued",
            "It starts after the prompts before it:",
        ),
        ("HL2RS_Prompt_Next", "Next prompt"),
        (
            "HL2RS_AgentUpload",
            "Your words go to the agent's provider; a picture, the state of this view and recent logs go only if the agent needs them.",
        ),
        ("HL2RS_Prompt_Cancelled", "Prompt cancelled."),
        ("HL2RS_Prompt_TimedOut", "Prompt stopped: it took too long."),
        ("HL2RS_Prompt_Failed", "Prompt failed"),
        ("HL2RS_Prompt_Cheats", "sv_cheats is now 1."),
        ("HL2RS_Prompt_Idle", "No prompt is running."),
    ]);
    extensions
        .localization
        .extend(objectives::hud_text::PLACEHOLDERS.iter().copied());
    extensions.commands(&commands::specs::<hl2_ui::console::Console>())?;
    extensions.commands(&[
        objectives::command::spec::<hl2_ui::console::Console>(),
        perf_record::spec::<hl2_ui::console::Console>(),
        drone::spec::<hl2_ui::console::Console>(),
        gameplay_console::SPEC,
        session::SPEC,
        report::SPEC,
        gameplay_console::SHOW,
    ])?;
    extensions.commands(&prompt::SPECS)?;
    extensions.commands(&shortcuts::SPECS)?;
    chat_mode::install(extensions)?;
    extensions.select_player_chat(messages::chat)?;
    extensions.select_standard_background(standard_background::forced)?;
    extensions.select_console_input(
        "hl2-debug",
        console_editing::handle,
        Some(console_editing::CONSOLE_REVERSE_SEARCH),
    )?;
    extensions.bindings.extend_from_slice(DEFAULT_BINDINGS);
    extensions.initialize.extend([
        drop_retired_bindings as fn(&mut _),
        shortcuts::adopt_loadout_key,
        gameplay_console::restore,
    ]);
    let backlog = std::sync::Arc::new(prompt::backlog::Backlog::default());
    extensions.text_files.push(backlog);
    // `exec` and `objectives load` find scenario files (such as `cfg/manhack_trilogy.json`) beside the launch folder.
    extensions.script_folders.push(".".into());
    // The session watcher sets the agent status on every message: not worth a log line each.
    extensions
        .quiet_remote
        .extend(["agent_status", "say_as", session::COMMAND]);
    Ok(())
}
/// Draws the overlays in the console's font at its size, which follows the screen height.
pub fn painter(console: &hl2_ui::console::Console) -> overlay::OverlayPainter<'_> {
    overlay::OverlayPainter {
        canvas: &console.canvas,
        font: console.overlay_font(),
        scale: hl2_ui::proportional::dialog_scale(glam::vec2(
            console.canvas.width(),
            console.canvas.height(),
        )),
    }
}

#[cfg(test)]
mod ui_tests;
