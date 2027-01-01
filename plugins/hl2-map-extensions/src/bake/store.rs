//! Baked light on disk: a file for each map file and one for each of its styles, so that a game
//! started again reads it. A file says what it was made from; one that is damaged, of another
//! version or made from something else is as good as none. All of it can be made again, so nothing
//! here is an error.

use super::inputs::{Sum, VERSION};
use super::keep::{Baked, Faces, Keys, Models};
use super::packed::{self, Packed, fields};
use std::collections::BTreeMap;
use std::fs;
use std::hash::Hasher;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, SystemTime};

/// What every file begins with.
const MARK: &[u8; 8] = b"HL2RSLIT";
const ENDING: &str = "light";
/// That of a file being written.
const UNFINISHED: &str = "light-part";
/// Nothing that is read whole is larger.
const LARGEST: u64 = 1 << 30;
/// More than what stands before the light takes.
const HEAD: u64 = 1 << 12;
const DAY: Duration = Duration::from_hours(24);

/// When files go that could still be used.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) unused: Duration,
    pub(crate) bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            unused: 30 * DAY,
            bytes: 512 << 20,
        }
    }
}

/// Whose light a file has.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Name {
    /// The folder of the map files; empty for those built into the plugin and pushed ones.
    pub(crate) set: String,
    pub(crate) game: String,
    /// The map file's name.
    pub(crate) file: String,
    /// Empty for what every style has.
    pub(crate) style: String,
}
fields!(Name {
    set,
    game,
    file,
    style
});

impl Name {
    pub(super) fn sum(&self) -> u64 {
        let mut all = Vec::new();
        self.pack(&mut all);
        sum(&all)
    }

    /// Readable, and apart from others by the number at its end.
    fn file_name(&self) -> String {
        let plain = |text: &str| -> String {
            let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
            text.chars().take(48).map(plain).collect()
        };
        let parts = [&self.game, &self.file, &self.style].map(|part| plain(part));
        let parts = parts.iter().filter(|part| !part.is_empty());
        let parts = parts.cloned().collect::<Vec<_>>().join("-");
        format!("{parts}-{:08x}.{ENDING}", self.sum() as u32)
    }
}

fn sum(bytes: &[u8]) -> u64 {
    let mut sum = Sum::default();
    sum.write(bytes);
    sum.write_usize(bytes.len());
    sum.finish()
}

/// What stands before the light in a file, after the mark and the version.
struct Head {
    name: Name,
    keys: Keys,
    /// The lengths of the faces' light and the models', and the sums over them.
    lengths: (u64, u64),
    sums: (u64, u64),
}
fields!(Head {
    name,
    keys,
    lengths,
    sums
});

impl Head {
    /// The version in front of a file, if it is one of ours, and the rest of it.
    fn version(bytes: &[u8]) -> Option<(u32, &[u8])> {
        let mut rest = bytes.strip_prefix(MARK)?;
        Some((u32::unpack(&mut rest)?, rest))
    }

    /// That of a file of this version, whose own sum is right.
    fn read(bytes: &[u8]) -> Option<(Self, &[u8])> {
        let (version, mut rest) = Self::version(bytes)?;
        let own = rest;
        let head = Self::unpack(&mut rest).filter(|_| version == VERSION)?;
        let read = own.len() - rest.len();
        (u64::unpack(&mut rest)? == sum(&own[..read])).then_some((head, rest))
    }

    fn write(&self) -> Vec<u8> {
        let mut own = Vec::new();
        self.pack(&mut own);
        let mut all = MARK.to_vec();
        VERSION.pack(&mut all);
        all.extend_from_slice(&own);
        sum(&own).pack(&mut all);
        all
    }
}

/// A set of map files: whose light stays when its folder is tidied.
#[derive(Clone, Debug, Default)]
pub(crate) struct Known {
    pub(crate) set: String,
    /// All that the set has; `None` when only some of its files were read.
    pub(crate) names: Option<Vec<Name>>,
    /// What the map being built uses.
    pub(crate) used: Vec<Name>,
}

/// How many files there are, and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
}

enum Job {
    Write(Name, Keys, Arc<Faces>, Arc<Models>),
    Tidy(Known),
}

/// A folder of such files. They are written and removed on a thread of their own.
pub(crate) struct Store {
    folder: PathBuf,
    /// What the files read or written so far were made from.
    have: Mutex<BTreeMap<Name, Keys>>,
    jobs: Option<mpsc::Sender<Job>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Store {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self::with(folder, Limits::default())
    }

    pub(crate) fn with(folder: PathBuf, limits: Limits) -> Self {
        let (jobs, work) = mpsc::channel();
        let own = folder.clone();
        let worker = std::thread::Builder::new().name("map-ext-light".into());
        let worker = worker.spawn(move || {
            for job in work {
                match job {
                    // What could not be written is baked again another time.
                    Job::Write(name, keys, faces, models) => {
                        let _ = write(&own, &name, keys, (&*faces, &*models));
                    }
                    Job::Tidy(known) => tidy(&own, &known, limits, SystemTime::now()),
                }
            }
        });
        Self {
            folder,
            have: Mutex::default(),
            jobs: Some(jobs),
            worker: worker.ok(),
        }
    }

    fn have(&self) -> MutexGuard<'_, BTreeMap<Name, Keys>> {
        self.have.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            // Without its thread nothing is written.
            let _ = jobs.send(job);
        }
    }

    /// The light in the file of this name, as far as it was made from `keys`.
    pub(super) fn read(&self, name: &Name, keys: Keys) -> (Option<Faces>, Option<Models>) {
        let of_other = |own: &Keys| own.0 != keys.0 && own.1 != keys.1;
        if self.have().get(name).is_some_and(of_other) {
            return (None, None);
        }
        let Some((found, light)) = read(&self.folder.join(name.file_name()), name, keys) else {
            return (None, None);
        };
        self.have().insert(name.clone(), found);
        light
    }

    /// Has the file of this name hold this light, if it does not.
    pub(super) fn keep(&self, name: &Name, keys: Keys, baked: &Baked) {
        if self.have().insert(name.clone(), keys) != Some(keys) {
            let (faces, models) = (baked.faces.clone(), baked.models.clone());
            self.send(Job::Write(name.clone(), keys, faces, models));
        }
    }

    /// Removes the files that no longer serve, once those before are written.
    pub(crate) fn tidy(&self, known: Known) {
        self.send(Job::Tidy(known));
    }

    pub(crate) fn size(&self) -> Size {
        let all = ours(&self.folder).into_iter();
        all.fold(Size::default(), |sum, file| Size {
            files: sum.files + 1,
            bytes: sum.bytes + file.bytes,
        })
    }
}

/// Ends once all is written.
impl Drop for Store {
    fn drop(&mut self) {
        self.jobs = None;
        let _ = self.worker.take().map(|worker| worker.join());
    }
}

type Light = (Option<Faces>, Option<Models>);

fn read(path: &Path, name: &Name, keys: Keys) -> Option<(Keys, Light)> {
    let mut file = fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(HEAD)
        .read_to_end(&mut bytes)
        .ok()?;
    let (head, rest) = Head::read(&bytes)?;
    let begins = bytes.len() - rest.len();
    let all = head.lengths.0.checked_add(head.lengths.1)?;
    let right = head.name == *name && begins as u64 + all == length && length <= LARGEST;
    let (faces, models) = (head.keys.0 == keys.0, head.keys.1 == keys.1);
    if !right || !faces && !models {
        return right.then_some((head.keys, (None, None)));
    }
    file.read_to_end(&mut bytes).ok()?;
    let all = bytes.get(begins..)?;
    let (own, others) = all.split_at_checked(head.lengths.0 as usize)?;
    if sum(own) != head.sums.0 || sum(others) != head.sums.1 {
        return None;
    }
    // One that is wanted and can not be read makes the whole file as good as none.
    let faces = faces.then(|| packed::whole(own).ok_or(())).transpose();
    let models = models.then(|| packed::whole(others).ok_or(())).transpose();
    let light = (faces.ok()?, models.ok()?);
    // When it was last used, for `tidy`: not every disk notes when a file is read.
    let now = fs::File::options().append(true).open(path);
    let _ = now.and_then(|file| file.set_modified(SystemTime::now()));
    Some((head.keys, light))
}

fn write(
    folder: &Path,
    name: &Name,
    keys: Keys,
    (faces, models): (&Faces, &Models),
) -> std::io::Result<()> {
    let (mut own, mut others) = (Vec::new(), Vec::new());
    faces.pack(&mut own);
    models.pack(&mut others);
    let head = Head {
        name: name.clone(),
        keys,
        lengths: (own.len() as u64, others.len() as u64),
        sums: (sum(&own), sum(&others)),
    };
    fs::create_dir_all(folder)?;
    let path = folder.join(name.file_name());
    // Another game may write the same one.
    let part = path.with_extension(format!("{}.{UNFINISHED}", std::process::id()));
    let written = fs::File::create(&part).and_then(|mut file| {
        let parts = [head.write(), own, others];
        parts.iter().try_for_each(|part| file.write_all(part))
    });
    let moved = written.and_then(|()| fs::rename(&part, &path));
    if moved.is_err() {
        let _ = fs::remove_file(&part);
    }
    moved
}

/// A file that this plugin made.
struct Ours {
    path: PathBuf,
    bytes: u64,
    used: SystemTime,
    unfinished: bool,
    version: u32,
    head: Option<Head>,
}

/// Those in a folder itself, by their endings and marks. Links are not followed.
fn ours(folder: &Path) -> Vec<Ours> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()));
    let own = files.filter_map(|entry| {
        let path = entry.path();
        let ending = path.extension()?.to_str()?;
        let unfinished = ending == UNFINISHED;
        if !unfinished && ending != ENDING {
            return None;
        }
        let about = entry.metadata().ok()?;
        let mut bytes = Vec::new();
        let file = fs::File::open(&path).ok()?;
        file.take(HEAD).read_to_end(&mut bytes).ok()?;
        let (version, _) = Head::version(&bytes)?;
        Some(Ours {
            bytes: about.len(),
            used: about.modified().ok()?,
            head: Head::read(&bytes).map(|(head, _)| head),
            path,
            unfinished,
            version,
        })
    });
    own.collect()
}

/// Removes what older versions made or a game left unfinished, the light of styles and files that
/// the set no longer has and what was long not used; then, above the size limit, the longest
/// unused. What a newer version made is that one's to remove.
fn tidy(folder: &Path, known: &Known, limits: Limits, now: SystemTime) {
    let remove = |file: &Ours| fs::remove_file(&file.path).is_ok();
    let mut stay = Vec::new();
    for file in ours(folder) {
        let unused = now.duration_since(file.used).unwrap_or_default();
        let goes = match (&file.head, file.version.cmp(&VERSION)) {
            _ if file.unfinished => unused > DAY,
            (_, std::cmp::Ordering::Greater) => false,
            (None, _) => true,
            (Some(head), _) if known.used.contains(&head.name) => false,
            (Some(head), _) => {
                let gone =
                    |names: &Vec<Name>| head.name.set == known.set && !names.contains(&head.name);
                known.names.as_ref().is_some_and(gone) || unused > limits.unused
            }
        };
        if !goes || !remove(&file) {
            stay.push(file);
        }
    }
    stay.sort_by_key(|file| file.used);
    let mut bytes: u64 = stay.iter().map(|file| file.bytes).sum();
    for file in &stay {
        let used = |head: &Head| known.used.contains(&head.name);
        let ours = !file.unfinished && file.head.as_ref().is_some_and(|head| !used(head));
        if bytes > limits.bytes && ours && remove(file) {
            bytes -= file.bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its sums are right, and what they are of is no light: another build wrote it otherwise.
    #[test]
    fn light_that_cannot_be_read_makes_a_file_as_good_as_none() {
        let own = format!("hl2-map-ext-unreadable-{}", std::process::id());
        let path = std::env::temp_dir().join(own);
        let (name, keys) = (Name::default(), (1, 2));
        let (mut faces, mut models) = (Vec::new(), Vec::new());
        Faces::default().pack(&mut faces);
        Models::default().pack(&mut models);
        let write = |own: &[u8], others: &[u8]| {
            let head = Head {
                name: name.clone(),
                keys,
                lengths: (own.len() as u64, others.len() as u64),
                sums: (sum(own), sum(others)),
            };
            fs::write(&path, [&head.write(), own, others].concat()).unwrap();
            read(&path, &name, keys).map(|(_, (faces, models))| (faces.is_some(), models.is_some()))
        };
        let found = [
            write(&faces, &models),
            write(&faces, &[9; 3]),
            write(&[9; 3], &models),
        ];
        fs::remove_file(&path).unwrap();
        assert_eq!(found, [Some((true, true)), None, None]);
    }
}
