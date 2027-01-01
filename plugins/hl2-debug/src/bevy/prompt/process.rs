//! The agent's process. It leads its own process group, so that ending it ends what it
//! started; dropping it does that.
use crate::prompt::Agent;
use crate::prompt::launch::{self, Launch};
use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

/// The most kept of what it prints.
const PRINT_LIMIT: u64 = 4 * 1024 * 1024;

pub(super) struct Output {
    pub printed: String,
    pub errors: String,
}

pub(super) struct Process {
    child: Child,
    readers: Option<[JoinHandle<()>; 2]>,
    printed: Arc<Mutex<String>>,
    errors: Arc<Mutex<String>>,
    /// How much of each buffer `early_provider_error` has already scanned.
    printed_scanned: usize,
    errors_scanned: usize,
    /// A provider error already found, so later polls return it without rescanning.
    provider_error: Option<String>,
    files: Vec<std::path::PathBuf>,
}

/// Drains `from` into `kept`, so what the program prints so far can be read while it runs.
/// Past the limit the rest is read and dropped, so that the program is not held up.
fn reader(from: impl Read + Send + 'static, kept: Arc<Mutex<String>>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut from = from;
        let mut chunk = [0u8; 8192];
        // The start of a character whose rest comes with the next read.
        let mut pending: Vec<u8> = Vec::new();
        loop {
            match from.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    pending.extend_from_slice(&chunk[..read]);
                    append(&kept, &whole_characters(&mut pending));
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        append(&kept, &String::from_utf8_lossy(&pending));
    })
}

/// Takes the text out of `bytes`, invalid bytes replaced, but leaves a character cut off at
/// the end there.
fn whole_characters(bytes: &mut Vec<u8>) -> String {
    let mut text = String::new();
    let mut taken = 0;
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        taken += chunk.valid().len();
        let invalid = chunk.invalid();
        let last = taken + invalid.len() == bytes.len();
        if last && std::str::from_utf8(invalid).is_err_and(|e| e.error_len().is_none()) {
            break;
        }
        if !invalid.is_empty() {
            text.push(char::REPLACEMENT_CHARACTER);
            taken += invalid.len();
        }
    }
    bytes.drain(..taken);
    text
}

fn append(kept: &Arc<Mutex<String>>, text: &str) {
    if text.is_empty() {
        return;
    }
    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    if (kept.len() as u64) < PRINT_LIMIT {
        let room = (PRINT_LIMIT - kept.len() as u64) as usize;
        kept.push_str(&text[..text.floor_char_boundary(room)]);
    }
}

/// The complete lines of `buffer` past `scanned`, advancing `scanned` past them. The
/// last, still-growing line is left for the next call. `scanned` only ever rests at 0
/// or just past a `\n`, so slicing there is always on a character boundary.
fn complete_lines(buffer: &Arc<Mutex<String>>, scanned: &mut usize) -> String {
    let buffer = buffer.lock().unwrap_or_else(PoisonError::into_inner);
    if buffer.len() <= *scanned {
        return String::new();
    }
    let fresh = &buffer[*scanned..];
    let up_to = fresh.rfind('\n').map_or(0, |at| at + 1);
    let text = fresh[..up_to].to_owned();
    *scanned += up_to;
    text
}

fn buffered(buffer: &Arc<Mutex<String>>) -> String {
    buffer
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn write_private(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())
}

impl Process {
    /// Starts `program` in `folder`, without a shell.
    pub fn start(program: &Path, launch: Launch, folder: &Path) -> io::Result<Self> {
        for (path, text) in &launch.files {
            write_private(path, text)?;
        }
        let files = launch.files.iter().map(|(path, _)| path.clone()).collect();
        let mut command = Command::new(program);
        command
            .args(&launch.args)
            .envs(launch.env.iter().map(|(k, v)| (*k, v)))
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // A game started by an agent would hand its session on.
        for name in [
            "CLAUDECODE",
            "CLAUDE_CODE_ENTRYPOINT",
            "CLAUDE_CODE_SESSION_ID",
        ] {
            command.env_remove(name);
        }
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn()?;
        let printed = Arc::new(Mutex::new(String::new()));
        let errors = Arc::new(Mutex::new(String::new()));
        let readers = [
            reader(child.stdout.take().expect("piped"), printed.clone()),
            reader(child.stderr.take().expect("piped"), errors.clone()),
        ];
        Ok(Self {
            child,
            readers: Some(readers),
            printed,
            errors,
            printed_scanned: 0,
            errors_scanned: 0,
            provider_error: None,
            files,
        })
    }

    /// A provider error in what arrived since the last call, or the one already found.
    /// Only complete lines are scanned, each line once, so polling this every frame
    /// while the agent runs does not re-read and re-parse everything it has printed.
    pub fn early_provider_error(&mut self, agent: Agent) -> Option<String> {
        if let Some(error) = &self.provider_error {
            return Some(error.clone());
        }
        let printed = complete_lines(&self.printed, &mut self.printed_scanned);
        let errors = complete_lines(&self.errors, &mut self.errors_scanned);
        self.provider_error = launch::early_error(agent, &printed, &errors);
        self.provider_error.clone()
    }

    /// What it printed, once it has ended.
    pub fn finished(&mut self) -> Option<Output> {
        if matches!(self.child.try_wait(), Ok(None)) {
            return None;
        }
        self.end();
        let _ = self.readers.take()?.map(|r| r.join());
        Some(Output {
            printed: buffered(&self.printed),
            errors: buffered(&self.errors),
        })
    }

    /// Ends the whole group and reaps the program.
    fn end(&mut self) {
        let id = self.child.id();
        #[cfg(unix)]
        let group = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{id}")])
            .stderr(Stdio::null())
            .status();
        #[cfg(windows)]
        let group = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &id.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = group;
        let _ = self.child.kill();
        let _ = self.child.wait();
        for path in self.files.drain(..) {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Once reaped its id may belong to another program.
        if self.readers.is_some() {
            self.end();
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{Launch, Process, complete_lines, whole_characters};
    use crate::prompt::Agent;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn shell(script: &str) -> Launch {
        Launch {
            args: ["-c", script].map(Into::into).into(),
            env: Vec::new(),
            files: Vec::new(),
        }
    }

    fn alive(id: &str) -> bool {
        let mut kill = Command::new("/bin/kill");
        kill.args(["-0", id]).stderr(Stdio::null());
        kill.status().unwrap().success()
    }

    fn waited(mut done: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while !done() {
            if start.elapsed() > Duration::from_secs(10) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// A cancel, the time limit and closing the game all drop the process.
    #[test]
    fn dropping_it_ends_its_children_too() {
        let folder = std::env::temp_dir().join(format!("hl2rs-prompt-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let note = folder.join("child");
        let _ = std::fs::remove_file(&note);
        let launch = shell("sleep 60 & echo $! > child; wait");
        let process = Process::start(Path::new("/bin/sh"), launch, &folder).unwrap();
        let read = || std::fs::read_to_string(&note).unwrap_or_default();
        assert!(waited(|| read().ends_with('\n')));
        let child = read().trim().to_owned();
        assert!(alive(&child));
        drop(process);
        assert!(waited(|| !alive(&child)), "the child outlived the request");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The real OpenCode binary against the game's MCP server with fake tools, as a prompt run
    /// launches it. Manual diagnosis for a prompt that only shows "thinking": run with
    /// `--ignored` on a machine with opencode installed and network.
    #[test]
    #[ignore = "needs the opencode program, network and its free quota"]
    fn an_opencode_prompt_answers_or_fails_fast_through_the_games_mcp() {
        use crate::prompt::launch::{self, DEFAULT_MODEL, DEFAULT_VARIANT, Run};
        use crate::prompt::mcp::{Server, Tools};

        struct Fake;
        impl Tools for Fake {
            fn console(&self, command: &str) -> Result<String, String> {
                Ok(format!("ran {command}"))
            }
            fn look(&self, _drone: Option<(&str, &str)>) -> Result<Vec<Vec<u8>>, String> {
                Ok(vec![b"png".to_vec()])
            }
            fn files(&self) -> Result<String, String> {
                Ok("console.log".into())
            }
            fn read_file(&self, name: &str) -> Result<String, String> {
                Ok(format!("the text of {name}"))
            }
            fn edit_file(&self, name: &str, _old: &str, _new: &str) -> Result<String, String> {
                Ok(format!("edited {name}"))
            }
        }

        let program = launch::program(
            Agent::Opencode,
            std::env::var_os("PATH"),
            std::env::var_os("HOME"),
        )
        .expect("opencode is not installed");
        let server = Server::start("test-token".into(), Arc::new(Fake)).unwrap();
        let run = Run {
            url: &server.url,
            token: "test-token",
            instruction: "You carry out one request, then end with one short sentence. First read \
             console.log with read_file, as the game tells you to.",
            message: "The player's request:\nhi\n",
            model: Some((DEFAULT_MODEL, DEFAULT_VARIANT)),
        };
        let launch = launch::launch(Agent::Opencode, &run, &std::env::temp_dir()).unwrap();
        let mut process = Process::start(&program, launch, &std::env::temp_dir()).unwrap();
        let start = Instant::now();
        let mut output = None;
        while start.elapsed() < Duration::from_secs(180) {
            if let Some(error) = process.early_provider_error(Agent::Opencode) {
                // The provider refused and opencode keeps retrying silently; the game
                // fails the request with this error instead of waiting it out. Dropping
                // the process ends it here, as the job does.
                drop(process);
                assert!(!error.is_empty());
                return;
            }
            output = process.finished();
            if output.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let output = output.unwrap_or_else(|| panic!("opencode did not finish within 180 s"));
        let answer = launch::answer(Agent::Opencode, &output.printed);
        assert!(
            answer.is_ok(),
            "printed: {}\nstderr: {}",
            output.printed,
            output.errors
        );
        assert!(!answer.unwrap().is_empty());
    }

    #[test]
    fn a_character_cut_between_two_reads_stays_whole() {
        let mut bytes = "a\u{20ac}".as_bytes()[..3].to_vec();
        assert_eq!(whole_characters(&mut bytes), "a");
        bytes.extend_from_slice(&"\u{20ac}b".as_bytes()[2..]);
        assert_eq!(whole_characters(&mut bytes), "\u{20ac}b");
        assert!(bytes.is_empty());
        // Invalid bytes are replaced and do not break a cut character after them.
        bytes.extend_from_slice(b"x\xff\xe2\x82y\xe2\x82");
        assert_eq!(whole_characters(&mut bytes), "x\u{fffd}\u{fffd}y");
        assert_eq!(bytes, b"\xe2\x82");
    }

    #[test]
    fn each_complete_line_is_scanned_once() {
        let buffer = Arc::new(Mutex::new("one\ntw".to_owned()));
        let mut scanned = 0;
        assert_eq!(complete_lines(&buffer, &mut scanned), "one\n");
        assert_eq!(complete_lines(&buffer, &mut scanned), "");
        buffer.lock().unwrap().push_str("o\nthree");
        assert_eq!(complete_lines(&buffer, &mut scanned), "two\n");
        assert_eq!(complete_lines(&buffer, &mut scanned), "");
    }

    /// OpenCode logs the error in pieces, then neither prints nor ends.
    #[test]
    fn a_provider_error_is_found_while_the_program_still_runs() {
        let launch = shell(
            r#"printf 'starting\nerror.error="Free us' >&2; sleep 0.2; printf 'age limit"\n' >&2; sleep 60"#,
        );
        let mut process =
            Process::start(Path::new("/bin/sh"), launch, &std::env::temp_dir()).unwrap();
        let mut error = None;
        assert!(waited(|| {
            error = process.early_provider_error(Agent::Opencode);
            error.is_some()
        }));
        assert_eq!(error.as_deref(), Some("Free usage limit"));
        assert_eq!(process.early_provider_error(Agent::Opencode), error);
        assert!(process.finished().is_none(), "it still runs");
    }

    #[test]
    fn its_output_comes_when_it_ends_and_arguments_stay_whole() {
        let mut launch = shell("printf %s \"$0\"");
        launch.args.push(r#"a "b"; $(echo c)"#.into());
        let mut process =
            Process::start(Path::new("/bin/sh"), launch, &std::env::temp_dir()).unwrap();
        let mut output = None;
        assert!(waited(|| {
            output = process.finished();
            output.is_some()
        }));
        assert_eq!(output.unwrap().printed, r#"a "b"; $(echo c)"#);
    }
}
