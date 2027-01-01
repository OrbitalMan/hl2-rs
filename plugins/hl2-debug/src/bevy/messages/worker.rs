//! The thread that writes messages, one after the other so that their numbers keep their order.
//! It starts with the first message and ends with the game.
use super::Goal;
use super::picture::Pictures;
use crate::bevy::host::session;
use crate::messages::logs;
use crate::messages::snapshot::{Snapshot, Surveyed};
use crate::messages::store::{self, Folder, ensure_private_directory};
use crate::report;
use hl2_bevy::terminal_log::TerminalLog;
use serde_json::{Map, Value};
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

/// How long a report waits for the state, which comes at the end of the frame.
const PATIENCE: Duration = Duration::from_secs(2);

pub(super) struct Job {
    pub snapshot: Snapshot,
    pub pictures: Option<Pictures>,
    pub terminal: Option<TerminalLog>,
    /// For a report.
    pub more: Option<More>,
    pub goal: Goal,
}

/// What only a report has.
pub(super) struct More {
    pub cvars: Map<String, Value>,
    pub state: Option<Receiver<Value>>,
}

pub(super) enum Finished {
    Line(String),
    /// The folder for the `prompt` of that number.
    Folder(u64, Result<PathBuf, String>),
    Report(Result<PathBuf, String>),
}

#[derive(Default)]
pub(super) struct Worker {
    /// The thread's two ends, once it runs.
    thread: Option<(Sender<Job>, Mutex<Receiver<Finished>>)>,
    /// Messages whose line has not been printed yet.
    pending: usize,
}

impl Worker {
    pub fn busy(&self) -> bool {
        self.pending > 0
    }

    pub fn send(&mut self, job: Job) -> io::Result<()> {
        if self.thread.is_none() {
            let (jobs, work) = channel::<Job>();
            let (done, lines) = channel();
            std::thread::Builder::new()
                .name("hl2-agent-message".into())
                .spawn(move || {
                    use hl2_bevy::priority::{Priority, set_current_thread};
                    set_current_thread(Priority::Background);
                    while let Ok(job) = work.recv() {
                        if done.send(save(job)).is_err() {
                            break;
                        }
                    }
                })?;
            self.thread = Some((jobs, Mutex::new(lines)));
        }
        let (jobs, _) = self.thread.as_ref().expect("started above");
        (jobs.send(job)).map_err(|_| io::Error::other("the message thread stopped"))?;
        self.pending += 1;
        Ok(())
    }

    /// The line of a message that is written.
    pub fn finished(&mut self) -> Option<Finished> {
        let (_, lines) = self.thread.as_mut()?;
        match lines.get_mut().ok()?.try_recv() {
            Ok(line) => {
                self.pending -= 1;
                Some(line)
            }
            Err(TryRecvError::Empty) => None,
            // It broke off; the next message starts a new one.
            Err(TryRecvError::Disconnected) => {
                *self = Self::default();
                None
            }
        }
    }
}

/// Where messages go: beside the sessions and not in one, so that they outlive the game they
/// were sent in; without that folder, beside the settings file.
fn root() -> io::Result<PathBuf> {
    let sessions = std::env::temp_dir().join(session::PARENT);
    let messages = sessions.join("messages");
    let shared = ensure_private_directory(&sessions);
    if shared
        .and_then(|()| ensure_private_directory(&messages))
        .is_ok()
    {
        return Ok(messages);
    }
    let own = hl2_ui::config::Config::config_path().with_file_name("agent-messages");
    if let Some(parent) = own.parent() {
        std::fs::create_dir_all(parent)?;
    }
    ensure_private_directory(&own)?;
    Ok(own)
}

/// Makes the folder of a snapshot.
fn claim(goal: &Goal, snapshot: &Snapshot) -> io::Result<Folder> {
    if !matches!(goal, Goal::Report) {
        return Folder::claim(&root()?);
    }
    let executable = std::env::current_exe().ok();
    let started_in = std::env::current_dir().ok();
    let settings = hl2_ui::config::Config::config_path();
    let root = report::root(executable.as_deref(), started_in.as_deref(), &settings);
    std::fs::create_dir_all(&root)?;
    let root = root.canonicalize()?;
    let time = snapshot.local_time();
    // Without a clock on the wall, the seconds since 1970 tell reports apart as well.
    let name = time.map_or_else(|| format!("{:.3}", snapshot.unix), |time| time.name());
    Folder::report(&root, &name)
}

/// The files of a folder that is being written.
struct Files<'a> {
    folder: &'a Folder,
    names: Vec<&'static str>,
}

impl Files<'_> {
    fn write(&mut self, name: &'static str, bytes: &[u8]) -> io::Result<()> {
        self.names.push(name);
        self.folder.write(name, bytes)
    }

    fn json(&mut self, name: &'static str, value: &Value) -> io::Result<()> {
        match value {
            Value::Null => Ok(()),
            value => self.write(name, &serde_json::to_vec_pretty(value)?),
        }
    }
}

/// Writes a snapshot and says what there is to say of it.
fn save(mut job: Job) -> Finished {
    let found = job.snapshot.survey();
    let saved = write(&mut job, &found);
    let error = saved.as_ref().err().map(io::Error::to_string);
    let path = |saved: io::Result<Folder>| saved.map(|f| f.path).map_err(|e| e.to_string());
    match job.goal {
        Goal::Prompt(number) => Finished::Folder(number, path(saved)),
        Goal::Report => Finished::Report(path(saved)),
        Goal::Session(to) => Finished::Line(crate::messages::line(
            &to,
            &job.snapshot.text,
            job.snapshot.map_name(),
            found.aim.as_ref().map(|aim| aim.item.label()).as_deref(),
            match &saved {
                Ok(folder) => Ok((folder.number, &folder.path)),
                Err(_) => Err(error.as_deref().unwrap_or_default()),
            },
        )),
    }
}

fn write(job: &mut Job, found: &Surveyed) -> io::Result<Folder> {
    let snapshot = &job.snapshot;
    let folder = claim(&job.goal, snapshot)?;
    let mut files = Files {
        folder: &folder,
        names: Vec::new(),
    };
    for (name, png) in job.pictures.take().into_iter().flat_map(Pictures::receive) {
        files.write(name, &png)?;
    }
    for (name, text) in [
        (store::GEOMETRY, &found.geometry),
        (store::ENTITIES, &found.entities),
        (store::LIGHT, &found.light),
    ] {
        if let Some(text) = text {
            files.write(name, text.as_bytes())?;
        }
    }
    files.json(store::NPCS, &snapshot.npcs)?;
    files.json(store::UI, &snapshot.ui)?;
    let terminal = job.terminal.as_ref().map(TerminalLog::text);
    let size = match job.more {
        Some(_) => logs::ALL,
        None => logs::MESSAGE,
    };
    let printed = snapshot.logs(&terminal.unwrap_or_default(), size);
    for (name, text) in &printed {
        files.write(name, text.as_bytes())?;
    }
    if let Some(more) = job.more.take() {
        files.json(store::CVARS, &Value::Object(more.cvars))?;
        let state = more
            .state
            .and_then(|state| state.recv_timeout(PATIENCE).ok());
        let mut state = state.unwrap_or_default();
        // The console's whole output again, which `console.log` has without its secrets.
        let parts = state.get_mut("presentation");
        if let Some(parts) = parts.and_then(Value::as_object_mut) {
            parts.remove("console");
        }
        files.json(store::STATE, &state)?;
        let page = report::Page {
            snapshot,
            found,
            card: state["adapter"].as_str(),
            terminal: &printed[1].1,
            files: &files.names,
        };
        let page = page.text();
        files.write(store::REPORT, page.as_bytes())?;
    }
    // Last: it says that the others are there.
    let number = Some(folder.number).filter(|&number| number > 0);
    let summary = snapshot.summary(number, found.aim.as_ref(), &files.names);
    folder.write(store::SUMMARY, summary.as_bytes())?;
    if number.is_some()
        && let Some(root) = folder.path.parent()
        && let Err(error) = store::clean_up(root)
    {
        bevy::log::warn!("agent message: old messages were not removed: {error}");
    }
    Ok(folder)
}
