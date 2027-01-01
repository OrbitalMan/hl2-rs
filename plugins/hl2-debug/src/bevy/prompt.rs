//! `prompt` in the game (`crate::prompt`): once the snapshot is written, the agent runs beside
//! the game. Its commands arrive on the server's threads and run here one at a time, as the
//! remote console's do, and it gets each answer once the console has been quiet.
use super::messages::Messages;
use crate::prompt::launch::{self, Run};
use crate::prompt::line::Line;
use crate::prompt::{self, Agent, Limits, mcp};
use bevy::prelude::{App, IntoScheduleConfigs, Res, ResMut, Resource, Update};
use hl2_bevy::{gameplay::Gameplay, simulation::Simulation, ui_host::Console};
use hl2_ui::extensions::TextFiles;
use source_ui::console::panel::Level;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError, channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

mod files;
mod process;

/// An answer is complete once nothing more was printed for this long.
const QUIET: Duration = Duration::from_millis(1200);
/// The longest one command is waited for, and the longest answer kept.
const LONGEST: Duration = Duration::from_secs(30);
const ANSWER_LIMIT: usize = 12 * 1024;

struct Call {
    command: String,
    reply: SyncSender<Result<String, String>>,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    Command,
    /// A file was edited: `command` says which, and nothing is run.
    Edit,
    /// The game is pictured anew; the answer is the folder with the pictures.
    Look,
}

/// The server's side of the tools.
struct Bridge {
    calls: Mutex<Sender<Call>>,
    folder: PathBuf,
    files: Vec<Arc<dyn TextFiles>>,
}

impl Bridge {
    /// Hands a call to the game's thread and waits for its answer.
    fn ask(&self, command: String, kind: Kind) -> Result<String, String> {
        let (reply, answer) = sync_channel(1);
        let call = Call {
            command,
            reply,
            kind,
        };
        let calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        calls
            .send(call)
            .map_err(|_| "The request is over.".to_owned())?;
        drop(calls);
        let answer = answer.recv_timeout(LONGEST * 2);
        answer.unwrap_or_else(|_| Err("The request is over.".into()))
    }

    /// The contributor that offers `name`.
    fn offering(&self, name: &str) -> Result<&dyn TextFiles, String> {
        let found = self.files.iter().find(|files| files.offers(name));
        let found = found.map(AsRef::as_ref);
        found.ok_or_else(|| format!("{name} is not on offer; see `files`"))
    }
}

impl mcp::Tools for Bridge {
    fn console(&self, command: &str) -> Result<String, String> {
        self.ask(command.to_owned(), Kind::Command)
    }

    fn files(&self) -> Result<String, String> {
        // This request's own files first: the snapshot, the console log and the commands list.
        // They are read only on demand, so nothing is uploaded unless the agent asks.
        let mut names: Vec<String> = files::ON_DEMAND
            .iter()
            .filter(|(name, _)| self.folder.join(name).exists())
            .map(|(name, _)| (*name).to_owned())
            .collect();
        // A contributor with nothing to offer now does not hide them.
        for files in &self.files {
            names.extend(files.list().unwrap_or_default());
        }
        Ok(names.join("\n"))
    }

    fn read_file(&self, name: &str) -> Result<String, String> {
        if let Some(limit) = files::on_demand(name) {
            let text =
                std::fs::read_to_string(self.folder.join(name)).map_err(|e| e.to_string())?;
            return Ok(files::shortened(text, limit));
        }
        self.offering(name)?.read(name)
    }

    fn edit_file(&self, name: &str, old: &str, new: &str) -> Result<String, String> {
        // Asked first, so a request that is over or at its limit changes nothing.
        self.ask(format!("edit {name}"), Kind::Edit)?;
        self.offering(name)?.replace(name, old, new)
    }

    fn look(&self, drone: Option<(&str, &str)>) -> Result<Vec<Vec<u8>>, String> {
        if let Some((name, quality)) = drone {
            let line = format!("drone picture \"{name}\" \"{quality}\"");
            let printed = self.ask(line, Kind::Command)?;
            let png = std::fs::read(crate::drone::picture_file(&printed)?);
            return Ok(vec![png.map_err(|e| e.to_string())?]);
        }
        // Past the limit, or with the request over, the pictures of its start are left.
        let shot = self.ask("look".to_owned(), Kind::Look);
        let folder = shot.map(PathBuf::from);
        Ok(files::pictures(folder.as_deref().unwrap_or(&self.folder)))
    }
}

/// A command that ran, waiting for what it prints later.
struct Waiting {
    reply: SyncSender<Result<String, String>>,
    printed: String,
    mark: Vec<String>,
    later: usize,
    since: Instant,
    changed: Instant,
}

/// The agent's process and its door into the game; dropping it ends both.
struct Running {
    process: process::Process,
    calls: Mutex<Receiver<Call>>,
    _server: mcp::Server,
    waiting: Option<Waiting>,
    /// Something a command asked of a drone is still being told.
    telling: bool,
    /// A `look` that waits for its pictures.
    looking: Option<SyncSender<Result<String, String>>>,
    shot_asked: bool,
    commands: u32,
}

struct Job {
    /// Its pictures come under this number, those of a `look` too.
    number: u64,
    agent: Agent,
    limits: Limits,
    message: String,
    console_log: String,
    cheats: bool,
    sent: Instant,
    /// Whether another request ran before it, after it was sent.
    waited: bool,
    /// When its turn came.
    started: Instant,
    /// Pictures written and not used yet.
    folder: Option<Result<PathBuf, String>>,
    running: Option<Running>,
}

#[derive(Default)]
struct State {
    line: Line<Job>,
    /// The number of the last request.
    number: u64,
    /// The agent's commands run now, not the player's.
    serving: bool,
}

/// The requests, shared by the console's side and the system. One runs at a time.
#[derive(Resource, Clone, Default)]
pub(super) struct Control(Arc<Mutex<State>>);

impl Control {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes a request, which runs once those before it are over. Its snapshot shows what the
    /// player sees now; the caller asks for it under the number returned.
    pub fn send(&self, ui: &mut Console, text: &str) -> Option<u64> {
        let mut state = self.state();
        let now = Instant::now();
        let number = state.number + 1;
        let job = Job {
            number,
            agent: prompt::agent(&ui.source),
            limits: prompt::limits(&ui.source),
            message: text.to_owned(),
            console_log: files::console_log(ui),
            cheats: ui.source.cheats,
            sent: now,
            waited: state.line.busy(),
            started: now,
            folder: None,
            running: None,
        };
        let Some(ahead) = state.line.join(job) else {
            say(ui, "#HL2RS_Prompt_Busy");
            return None;
        };
        state.number = number;
        crate::messages::tell_upload(&mut ui.source);
        if ahead > 0 {
            let line = format!("{} {ahead}", localized(ui, "#HL2RS_Prompt_Queued"));
            ui.source.log(line);
        }
        Some(number)
    }

    /// Whether a request runs.
    pub fn active(&self) -> bool {
        self.state().line.running()
    }

    /// Whether the command being carried out comes from the request's agent.
    pub fn serving(&self) -> bool {
        self.state().serving
    }

    /// Where the pictures of the request `number` are; one that was stopped needs none.
    pub fn folder(&self, number: u64, folder: Result<PathBuf, String>) {
        let mut state = self.state();
        if let Some(job) = state.line.iter_mut().find(|job| job.number == number) {
            job.folder = Some(folder);
        }
    }

    /// Stops the running request, and with `all` those that wait.
    pub fn cancel(&self, sim: &mut Simulation, ui: &mut Console, all: bool) {
        let stopped = self.state().line.stop(all);
        if stopped == 0 {
            say(ui, "#HL2RS_Prompt_Idle");
            return;
        }
        ui.source.clear_snapshot();
        let mut line = localized(ui, "#HL2RS_Prompt_Cancelled");
        if stopped > 1 {
            line = format!("{line} (x{stopped})");
        }
        announce(sim, ui, line);
    }

    /// The game closes.
    pub fn stop(&self) {
        self.state().line.stop(true);
    }
}

pub(super) fn install(app: &mut App, control: Control) {
    let busy = |control: Res<Control>| control.state().line.busy();
    app.insert_resource(control)
        .add_systems(Update, drive.run_if(busy));
}

fn localized(ui: &Console, token: &str) -> String {
    ui.source.resources().localization.text(token)
}

fn say(ui: &mut Console, token: &str) {
    let line = localized(ui, token);
    ui.source.log(line);
}

/// A line that reaches the player with the console open or closed.
fn announce(sim: &mut Simulation, ui: &mut Console, line: String) {
    if !ui.source.console_shown() {
        sim.with_extensions(|extension, _| extension.remote_console_chat(&line));
    }
    ui.source.print(Level::ChatRemote, line);
}

pub(super) fn drive(
    control: Res<Control>,
    mut ui: ResMut<Console>,
    mut sim: ResMut<Simulation>,
    mut game: Option<ResMut<Gameplay>>,
    (messages, drones): (Option<Res<Messages>>, Option<Res<super::drones::Hangar>>),
) {
    let mut state = control.state();
    let Some(mut job) = state.line.turn(|next| next.begins(&mut ui)) else {
        return;
    };
    state.serving = true;
    drop(state);
    let folder = job.folder.take();
    let host = (messages.as_deref(), &*sim, job.number);
    let folder = job
        .running
        .as_mut()
        .map_or(folder.clone(), |running| running.pictured(folder, host));
    if let Some(running) = &mut job.running {
        running.telling = drones.is_some_and(|drones| drones.busy());
    }
    let outcome = job.step(folder, &mut ui, &mut sim, game.as_deref_mut());
    let mut state = control.state();
    state.serving = false;
    let Some(outcome) = outcome else {
        state.line.keep(job);
        return;
    };
    // The next one begins a frame later, once the drones of this one are gone.
    drop(state);
    ui.source.clear_snapshot();
    let speaker = job.agent.speaker();
    let mut line = match outcome {
        Ok(answer) => format!("{speaker}: {}", one_line(&answer)),
        Err(error) => error,
    };
    if ui.source.cheats && !job.cheats {
        line = format!("{line} {}", localized(&ui, "#HL2RS_Prompt_Cheats"));
    }
    announce(&mut sim, &mut ui, line);
}

fn one_line(text: &str) -> String {
    text.trim().replace(char::is_control, " ")
}

impl Job {
    /// Its turn has come: the time it waited does not count, and neither do the changes and
    /// settings of the requests before it.
    fn begins(&mut self, ui: &mut Console) {
        if self.waited {
            let title = localized(ui, "#HL2RS_Prompt_Next");
            ui.source
                .log(format!("{title}: {}", one_line(&self.message)));
        }
        self.started = Instant::now();
        self.cheats = ui.source.cheats;
    }

    /// Moves the request on; `Some` once it is over, with the answer or what to print.
    fn step(
        &mut self,
        folder: Option<Result<PathBuf, String>>,
        ui: &mut Console,
        sim: &mut Simulation,
        game: Option<&mut Gameplay>,
    ) -> Option<Result<String, String>> {
        if self.started.elapsed() >= Duration::from_secs(self.limits.seconds) {
            return Some(Err(localized(ui, "#HL2RS_Prompt_TimedOut")));
        }
        let failed = |ui: &Console, error: String| {
            let title = localized(ui, "#HL2RS_Prompt_Failed");
            Some(Err(format!("{title}: {}", one_line(&error))))
        };
        if self.running.is_none() {
            let folder = match folder? {
                Ok(folder) => folder,
                Err(error) => return failed(ui, error),
            };
            match self.start(&folder, ui) {
                Ok(running) => self.running = Some(running),
                Err(error) => return failed(ui, error),
            }
            let thinking = localized(ui, "#HL2RS_AgentThinking");
            let line = format!("{}: {thinking}", self.agent.speaker());
            if !ui.source.console_shown() {
                sim.with_extensions(|extension, _| extension.remote_console_chat(&line));
            }
            ui.source.log_snapshot_with_level(Level::ChatRemote, line);
            return None;
        }
        let limit = self.limits.commands;
        let running = self.running.as_mut().expect("started above");
        running.serve(limit, ui, sim, game);
        // A provider error can leave the agent retrying silently without ending (OpenCode
        // logs it at once, then neither prints nor exits): fail with it now instead of
        // sitting at "thinking" until the time limit.
        if let Some(error) = running.process.early_provider_error(self.agent) {
            return failed(ui, error);
        }
        let output = running.process.finished()?;
        match launch::answer(self.agent, &output.printed) {
            Ok(answer) => Some(Ok(answer)),
            Err(error) => {
                let detail = launch::error_detail(self.agent, &output.printed, &output.errors);
                if detail.is_empty() {
                    failed(ui, error)
                } else {
                    failed(ui, format!("{error}: {detail}"))
                }
            }
        }
    }

    fn start(&self, folder: &Path, ui: &Console) -> Result<Running, String> {
        let program = launch::program(
            self.agent,
            std::env::var_os("PATH"),
            std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")),
        )
        .ok_or_else(|| format!("{} is not installed", self.agent.name()))?;
        let token = crate::bevy::host::session::password().map_err(|e| e.to_string())?;
        let (calls, received) = channel();
        let bridge = Bridge {
            calls: Mutex::new(calls),
            folder: folder.to_owned(),
            files: ui.source.extensions.text_files.clone(),
        };
        let server =
            mcp::Server::start(token.clone(), Arc::new(bridge)).map_err(|e| e.to_string())?;
        std::fs::write(folder.join(files::CONSOLE_LOG), &self.console_log)
            .map_err(|e| e.to_string())?;
        std::fs::write(
            folder.join(files::COMMANDS_FILE),
            files::commands(&ui.source),
        )
        .map_err(|e| e.to_string())?;
        let instruction = files::instruction();
        let waited = self.waited.then(|| self.started.duration_since(self.sent));
        let message = files::message(&self.message, waited);
        let (model, variant) = crate::prompt::opencode_model(&ui.source);
        let run = Run {
            url: &server.url,
            token: &token,
            instruction: &instruction,
            message: &message,
            model: Some((&model, &variant)),
        };
        let launch = launch::launch(self.agent, &run, folder).ok_or("no agent chosen")?;
        let process =
            process::Process::start(&program, launch, folder).map_err(|e| e.to_string())?;
        Ok(Running {
            process,
            calls: Mutex::new(received),
            _server: server,
            waiting: None,
            telling: false,
            looking: None,
            shot_asked: false,
            commands: 0,
        })
    }
}

impl Running {
    /// Asks for the pictures a `look` waits for and hands them over; a folder that no `look`
    /// waits for is returned.
    fn pictured(
        &mut self,
        folder: Option<Result<PathBuf, String>>,
        (messages, sim, number): (Option<&Messages>, &Simulation, u64),
    ) -> Option<Result<PathBuf, String>> {
        let Some(reply) = &self.looking else {
            return folder;
        };
        match folder {
            Some(folder) => {
                let path = folder.map(|f| f.to_string_lossy().into_owned());
                let _ = reply.send(path);
                self.looking = None;
                self.shot_asked = false;
            }
            None if !self.shot_asked => {
                if let Some(messages) = messages {
                    messages.picture_for_prompt(sim, number);
                }
                self.shot_asked = true;
            }
            None => {}
        }
        None
    }

    /// Answers the command that waits, or runs the next one.
    fn serve(
        &mut self,
        limit: u32,
        ui: &mut Console,
        sim: &mut Simulation,
        game: Option<&mut Gameplay>,
    ) {
        if self.looking.is_some() {
            return;
        }
        if let Some(mut waiting) = self.waiting.take() {
            let later = files::since(ui, &waiting.mark);
            if later.len() != waiting.later {
                waiting.later = later.len();
                waiting.changed = Instant::now();
            }
            let swapping = game.is_some_and(|game| game.swapping_world());
            let changing = self.telling || sim.loading || swapping;
            let quiet = !changing && waiting.changed.elapsed() >= QUIET;
            if quiet || waiting.since.elapsed() >= LONGEST {
                let mut answer = waiting.printed;
                for line in later {
                    answer.push_str(&line);
                    answer.push('\n');
                }
                let _ = waiting
                    .reply
                    .send(Ok(files::shortened(answer, ANSWER_LIMIT)));
            } else {
                self.waiting = Some(waiting);
            }
            return;
        }
        let calls = self.calls.get_mut().unwrap_or_else(PoisonError::into_inner);
        let call = match calls.try_recv() {
            Ok(call) => call,
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => return,
        };
        if let Kind::Look = call.kind {
            if self.commands < limit {
                self.commands += 1;
                ui.source.log("prompt: look".to_owned());
                self.looking = Some(call.reply);
            } else {
                let _ = call.reply.send(Err("The command limit is reached.".into()));
            }
            return;
        }
        if let Kind::Edit = call.kind {
            let done = if self.commands < limit {
                self.commands += 1;
                ui.source
                    .log(format!("prompt: {}", one_line(&call.command)));
                Ok(String::new())
            } else {
                Err("The command limit is reached.".into())
            };
            let _ = call.reply.send(done);
            return;
        }
        let commands = match prompt::admit(&call.command, limit - self.commands, |name| {
            ui.source.has_alias(name)
        }) {
            Ok(commands) => commands,
            Err(error) => {
                ui.source.log(format!("prompt: {error}"));
                let _ = call.reply.send(Err(error));
                return;
            }
        };
        self.commands += commands.len() as u32;
        ui.source
            .log(format!("prompt: ] {}", one_line(&call.command)));
        let mark = files::mark(ui);
        let printed = hl2_bevy::rcon::run_captured(ui, sim, game, Ok(commands));
        self.waiting = Some(Waiting {
            reply: call.reply,
            printed,
            mark,
            later: 0,
            since: Instant::now(),
            changed: Instant::now(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Bridge, Control, files};
    use crate::messages::store;
    use crate::prompt::mcp::Tools;
    use std::sync::{Mutex, mpsc};

    #[test]
    fn where_the_words_go_is_told_once_per_run() {
        let mut source = hl2_ui::console::Console::default();
        let mut extensions = hl2_ui::extensions::Extensions::default();
        crate::register(&mut extensions).unwrap();
        extensions.install(&mut source);
        let mut ui = hl2_bevy::ui_host::Console::new(source);
        let hint = super::localized(&ui, "#HL2RS_AgentUpload");
        let control = Control::default();
        assert_eq!(control.send(&mut ui, "one"), Some(1));
        assert_eq!(control.send(&mut ui, "two"), Some(2));
        ui.source.remote.from_rcon = true;
        ui.source.execute("agent_session 60");
        ui.source.remote.from_rcon = false;
        assert_eq!(ui.source.execute_player("say three").len(), 1);
        let output = ui.source.shell.panel.output.iter();
        assert_eq!(output.filter(|line| line.text == hint).count(), 1);
    }

    #[test]
    fn the_snapshot_is_listed_and_read_on_demand_only() {
        let folder =
            std::env::temp_dir().join(format!("hl2rs-prompt-bridge-{}", std::process::id()));
        // Not a drop guard: clear a stale folder a panicked earlier run left behind.
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for (name, text) in [
            (store::SUMMARY, "mine"),
            (files::CONSOLE_LOG, "the log"),
            (files::COMMANDS_FILE, "the commands"),
        ] {
            std::fs::write(folder.join(name), text).unwrap();
        }
        std::fs::write(folder.join(store::VIEW), b"png").unwrap();
        let (tx, _rx) = mpsc::channel();
        let bridge = Bridge {
            calls: Mutex::new(tx),
            folder: folder.clone(),
            files: Vec::new(),
        };
        let list = bridge.files().unwrap();
        for name in [store::SUMMARY, files::CONSOLE_LOG, files::COMMANDS_FILE] {
            assert!(list.contains(name), "{list}");
        }
        assert!(!list.contains(store::VIEW), "{list}");
        assert_eq!(bridge.read_file(store::SUMMARY).unwrap(), "mine");
        assert_eq!(
            bridge.read_file(files::COMMANDS_FILE).unwrap(),
            "the commands"
        );
        assert!(bridge.read_file("../console.log").is_err());
        assert!(bridge.read_file(store::VIEW).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
