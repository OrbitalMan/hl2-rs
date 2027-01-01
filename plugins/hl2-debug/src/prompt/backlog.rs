//! The backlog of the in-game prompt: what a request found and could not fix, whichever map it
//! was on. It is one file of a checkout, offered to the agent as `backlog`.
use hl2_ui::extensions::TextFiles;
use std::path::PathBuf;

const NAME: &str = "backlog";
/// Where it lies in a checkout.
const FILE: &str = "docs/backlogs/prompt-backlog.md";
const MAX_BYTES: usize = 256 * 1024;

#[derive(Debug)]
pub(crate) struct Backlog {
    path: PathBuf,
}

impl Default for Backlog {
    fn default() -> Self {
        Self { path: FILE.into() }
    }
}

impl TextFiles for Backlog {
    fn list(&self) -> Result<Vec<String>, String> {
        let there = self.path.is_file();
        Ok(there.then(|| NAME.to_owned()).into_iter().collect())
    }

    fn read(&self, _: &str) -> Result<String, String> {
        std::fs::read_to_string(&self.path).map_err(|e| e.to_string())
    }

    fn replace(&self, name: &str, old: &str, new: &str) -> Result<String, String> {
        let text = self.read(name)?;
        let found = text.matches(old).count();
        if old.is_empty() || found != 1 {
            return Err(format!(
                "`old` must stand once in {name}; it stands {found} times"
            ));
        }
        let text = text.replacen(old, new, 1);
        if text.len() > MAX_BYTES {
            return Err(format!("{name} would be larger than {MAX_BYTES} bytes"));
        }
        let part = self.path.with_extension("part");
        std::fs::write(&part, text).map_err(|e| e.to_string())?;
        std::fs::rename(&part, &self.path).map_err(|e| e.to_string())?;
        Ok(format!("{name} is written."))
    }
}

#[cfg(test)]
mod tests {
    use super::{Backlog, NAME};
    use hl2_ui::extensions::TextFiles;

    #[test]
    fn an_entry_is_added_where_the_text_stands_once() {
        let path = std::env::temp_dir().join(format!("hl2rs-backlog-{}.md", std::process::id()));
        let backlog = Backlog { path: path.clone() };
        assert!(!backlog.offers(NAME), "outside a checkout");
        std::fs::write(&path, "# Backlog\n\n## Open\n").unwrap();
        assert!(backlog.offers(NAME) && !backlog.offers("other"));
        assert!(backlog.replace(NAME, "", "all").is_err());
        assert!(backlog.replace(NAME, "#", "-").is_err(), "stands thrice");
        backlog
            .replace(NAME, "## Open\n", "## Open\n\n### A door\n")
            .unwrap();
        let text = backlog.read(NAME).unwrap();
        assert_eq!(text, "# Backlog\n\n## Open\n\n### A door\n");
        let _ = std::fs::remove_file(path);
    }
}
