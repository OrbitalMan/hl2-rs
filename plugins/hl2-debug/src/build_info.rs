//! Which source the running game was built from: what the build script wrote beside it.
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE: &str = "build-bevy-info.json";

/// A field is missing when git or an older script did not say.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Build {
    pub git_commit: Option<String>,
    /// It holds changes that are in no commit.
    pub git_dirty: Option<bool>,
    pub git_branch: Option<String>,
    pub built_utc: Option<String>,
    pub profile: Option<String>,
    pub plugins: Option<String>,
}

impl Build {
    /// Read as the game starts: a build made while it runs replaces the file.
    pub fn beside(executable: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(executable.with_file_name(FILE)).ok()?;
        serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
    }

    /// The commit in a report's words.
    pub fn commit(&self) -> String {
        let commit = self.git_commit.as_deref().unwrap_or("unknown");
        let dirty = match self.git_dirty {
            Some(true) => " with uncommitted changes",
            _ => "",
        };
        format!("{commit}{dirty}")
    }
}

#[cfg(test)]
mod tests {
    use super::Build;

    #[test]
    fn the_build_is_read_with_what_it_says() {
        let folder = std::env::temp_dir().join(format!("hl2rs-build-info-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let game = folder.join("hl2-bevy");
        assert_eq!(Build::beside(&game), None);
        let text = "\u{feff}{\"git_commit\": \"abc\", \"git_dirty\": true, \"assets\": []}";
        std::fs::write(folder.join(super::FILE), text).unwrap();
        let build = Build::beside(&game).unwrap();
        assert_eq!(build.commit(), "abc with uncommitted changes");
        assert_eq!(build.git_branch, None);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
