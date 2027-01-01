//! `report <what is wrong or wanted>`: the player's words with everything about the moment they
//! were sent, in a folder of its own that stays until someone has made a backlog item of it.
//! It is the snapshot of a message (`crate::messages`) with more in it, and goes to nobody.
use crate::commands::{Host, Request};
use crate::messages::snapshot::{Snapshot, Surveyed};
use crate::messages::{first_word, one_line, store};
use hl2_ui::console::commands::{Spec, command};
use hl2_ui::console::{Console, Effect};
use source_ui::console::command::Arg;
use std::fmt::Write;
use std::path::{Path, PathBuf};

const COMMAND: &str = "report";
/// The folder of the reports, in a checkout or beside the settings file.
pub const FOLDER: &str = "reports";
/// Lines of the terminal's warnings in the report itself.
const WARNINGS: usize = 20;

pub const SPEC: Spec = command(
    COMMAND,
    "report <text>: save a bug report or a wish with pictures, logs and dumps of this moment in the reports folder",
    &[Arg::Free],
    |_, spec, args| match effect(&args.join(" ")) {
        None => Err(spec.usage()),
        effect => Ok(effect),
    },
);

/// Asks the host for the report; `None` without a text.
pub(crate) fn effect(text: &str) -> Option<Effect> {
    let text = text.trim();
    let request = || Request::Report(text.to_owned());
    (!text.is_empty()).then(|| <Console as Host>::effect(request()))
}

/// The text of a typed `report` line as it was typed, quotes and semicolons too.
pub(crate) fn typed(line: &str) -> Option<&str> {
    let (first, rest) = first_word(line);
    first.eq_ignore_ascii_case(COMMAND).then_some(rest)
}

/// Where reports go: into the checkout the game was built in or started from, else beside the
/// settings file.
pub fn root(executable: Option<&Path>, started_in: Option<&Path>, settings: &Path) -> PathBuf {
    let starts = [executable, started_in].into_iter().flatten();
    let found = starts
        .flat_map(Path::ancestors)
        .find(|folder| folder.join("docs/backlogs").is_dir() && folder.join("crates").is_dir());
    match found {
        Some(checkout) => checkout.join(FOLDER),
        None => settings.with_file_name(FOLDER),
    }
}

/// What a file of a report is.
fn about(file: &str) -> &'static str {
    match file {
        store::VIEW => "the game without console and menus",
        store::UI_VIEW => "the screen with its menus",
        store::CONSOLE_LOG => "the developer console",
        store::TERMINAL_LOG => "the terminal's log",
        store::GEOMETRY => "brushes, props and brush entities in view and around",
        store::ENTITIES => "every entity of the map, nearest first, with state and keys",
        store::NPCS => {
            "every NPC alive and shown: schedule, task, conditions, enemy, goal and route"
        }
        store::LIGHT => "what lights the surface under the crosshair",
        store::UI => "windows, menus, inventory",
        store::STATE => {
            "the state of the run as `--report` writes it: simulation, AI, physics, sound, sky, shadows, water, visibility, and frame times with `--profile`"
        }
        store::CVARS => "every setting of the console",
        _ => "",
    }
}

/// What the report says besides the snapshot.
pub struct Page<'a> {
    pub snapshot: &'a Snapshot,
    pub found: &'a Surveyed,
    /// The graphics card, when the state names it.
    pub card: Option<&'a str>,
    /// What the terminal showed, without secrets.
    pub terminal: &'a str,
    pub files: &'a [&'a str],
}

impl Page<'_> {
    /// `report.md`.
    pub fn text(&self) -> String {
        let shot = self.snapshot;
        let build = shot.build.as_deref();
        let said = |value: Option<&String>| value.map_or("unknown", String::as_str).to_owned();
        let game = shot.game.as_deref().unwrap_or("no game");
        let mut map = format!("{game}, {}, {:.1} s", shot.map_name(), shot.map_time);
        if shot.paused {
            map += ", paused";
        }
        if shot.background {
            map += ", behind the main menu";
        }
        let aim = self.found.aim.as_ref();
        let aim = aim.map_or("nothing".into(), |aim| {
            format!("{} at {:?}", aim.item.label(), aim.point)
        });
        let time = shot.local_time().map_or("unknown".into(), |t| t.text());
        let rows = [
            ("Time", time),
            ("Commit", build.map_or("unknown".into(), |b| b.commit())),
            ("Branch", said(build.and_then(|b| b.git_branch.as_ref()))),
            (
                "Build",
                format!(
                    "{}, plugins {}, built {}",
                    said(build.and_then(|b| b.profile.as_ref())),
                    said(build.and_then(|b| b.plugins.as_ref())),
                    said(build.and_then(|b| b.built_utc.as_ref())),
                ),
            ),
            (
                "System",
                format!(
                    "{} {}, {}",
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                    self.card.unwrap_or("unknown graphics card")
                ),
            ),
            ("Map", map),
            ("Crosshair", aim),
        ];
        let mut text = format!("# Report\n\n{}\n\n## Where and when\n\n", shot.text.trim());
        for (name, value) in rows {
            let _ = writeln!(text, "- {name}: {}", one_line(&value));
        }
        let _ = write!(text, "\nGo there:\n\n```\n{}\n```\n", shot.go_there());
        if let Some(arguments) = shot.ui["restart"].as_str() {
            let _ = write!(text, "\nLaunch arguments:\n\n```\n{arguments}\n```\n");
        }
        let warned = |line: &&str| {
            [" WARN ", "ERROR "]
                .iter()
                .any(|level| line.contains(level))
        };
        let warnings: Vec<&str> = self.terminal.lines().filter(warned).collect();
        if !warnings.is_empty() {
            let last = &warnings[warnings.len().saturating_sub(WARNINGS)..];
            let _ = write!(
                text,
                "\n## Last warnings and errors ({} of {})\n\n```\n{}\n```\n",
                last.len(),
                warnings.len(),
                last.join("\n")
            );
        }
        text += "\n## Files\n\n";
        for file in self.files {
            let _ = writeln!(text, "- `{file}`: {}", about(file));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_info::Build;
    use crate::ui_tests::console;
    use std::sync::Arc;

    fn asked(text: &str) -> Effect {
        <Console as Host>::effect(Request::Report(text.into()))
    }

    #[test]
    fn a_report_is_taken_as_typed_and_needs_a_text() {
        let mut console = console();
        console.submit_local(r#"report  the "door"; it sticks "#);
        let effects = console.tick(0.);
        assert!(
            effects.contains(&asked(r#"the "door"; it sticks"#)),
            "{effects:?}"
        );
        // From a key, a script or an agent: it costs nothing and goes nowhere.
        assert_eq!(console.execute("report it sticks"), [asked("it sticks")]);
        for line in ["report", "report  "] {
            console.submit_local(line);
            let last = console.shell.panel.output.back().unwrap();
            assert!(last.text.contains("report <text>"), "{}", last.text);
        }
    }

    #[test]
    fn reports_go_into_the_checkout_or_beside_the_settings() {
        let base = std::env::temp_dir().join(format!("hl2rs-report-root-{}", std::process::id()));
        let checkout = base.join("checkout");
        for folder in ["docs/backlogs", "crates", "bin"] {
            std::fs::create_dir_all(checkout.join(folder)).unwrap();
        }
        let (game, settings) = (checkout.join("bin/hl2-bevy"), base.join("hl2-config.json"));
        assert_eq!(root(Some(&game), None, &settings), checkout.join("reports"));
        let elsewhere = base.join("hl2-bevy");
        assert_eq!(
            root(Some(&elsewhere), Some(&checkout), &settings),
            checkout.join("reports")
        );
        assert_eq!(
            root(Some(&elsewhere), None, &settings),
            base.join("reports")
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn the_page_says_what_where_and_on_which_build() {
        let snapshot = Snapshot {
            text: "the door sticks\nevery time".into(),
            map: Some("d1_trainstation_02".into()),
            build: Some(Arc::new(Build {
                git_commit: Some("abc123".into()),
                git_dirty: Some(false),
                ..Default::default()
            })),
            ui: serde_json::json!({"restart": "--map d1_trainstation_02"}),
            ..Default::default()
        };
        let page = Page {
            snapshot: &snapshot,
            found: &Surveyed::default(),
            card: Some("Apple M1 Pro"),
            terminal: "T  INFO a: fine\nT  WARN a: odd\nT ERROR a: broken\n",
            files: &[store::VIEW, store::STATE],
        };
        let text = page.text();
        for part in [
            "the door sticks\nevery time\n",
            "- Commit: abc123\n",
            "Apple M1 Pro",
            "d1_trainstation_02",
            "setpos ",
            "--map d1_trainstation_02",
            "(2 of 2)\n\n```\nT  WARN a: odd\nT ERROR a: broken\n```",
            "- `view.png`: the game without",
        ] {
            assert!(text.contains(part), "{part}\n{text}");
        }
        assert!(!text.contains("a: fine"), "{text}");
    }

    #[test]
    fn every_file_of_a_report_is_explained() {
        for file in store::REPORT_FILES {
            assert!(!about(file).is_empty(), "{file}");
        }
    }
}
