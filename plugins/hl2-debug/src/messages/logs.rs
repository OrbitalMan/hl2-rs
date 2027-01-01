//! What the console and the terminal printed, as it is saved with a message or a report.

/// How much of a log is saved.
#[derive(Clone, Copy)]
pub(crate) struct Size {
    lines: usize,
    /// The most a line may be long.
    line_bytes: usize,
}

/// With a message, which an agent reads.
pub(crate) const MESSAGE: Size = Size {
    lines: 200,
    line_bytes: 400,
};
/// In a report.
pub(crate) const ALL: Size = Size {
    lines: usize::MAX,
    line_bytes: usize::MAX,
};
/// What follows one of these on a line is taken for a secret.
const SECRET: [&str; 8] = [
    "password",
    "passwd",
    "token",
    "secret",
    "apikey",
    "api_key",
    "authorization",
    "bearer",
];

/// The last lines, oldest first: repeated ones told once with their count, secrets
/// taken out.
pub(crate) fn log_of<'a>(
    lines: impl Iterator<Item = &'a str>,
    password: &str,
    size: Size,
) -> String {
    let mut told: Vec<(String, usize)> = Vec::new();
    for line in lines {
        let line = shortened(without_secrets(line, password), size.line_bytes);
        let line = line.replace('\n', " ");
        match told.last_mut() {
            Some((last, times)) if *last == line => *times += 1,
            _ => told.push((line, 1)),
        }
    }
    let skipped = told.len().saturating_sub(size.lines);
    let told = told.into_iter().skip(skipped);
    let told = told.map(|(line, times)| match times {
        1 => line + "\n",
        _ => format!("{line} (x{times})\n"),
    });
    told.collect()
}

fn without_secrets(line: &str, password: &str) -> String {
    let line = match password.is_empty() {
        true => line.to_owned(),
        false => line.replace(password, "[removed]"),
    };
    let lower = line.to_ascii_lowercase();
    let ends = SECRET
        .iter()
        .filter_map(|word| Some(lower.find(word)? + word.len()));
    match ends.min() {
        Some(end) if end < line.len() => format!("{} [removed]", &line[..end]),
        _ => line,
    }
}

/// `text` cut to `limit` bytes, saying so.
pub(crate) fn shortened(mut text: String, limit: usize) -> String {
    if text.len() > limit {
        text.truncate(text.floor_char_boundary(limit));
        text.push_str("\n... (cut)");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{ALL, MESSAGE, log_of};

    #[test]
    fn the_console_log_collapses_repeats_drops_secrets_and_keeps_the_newest() {
        let lines = [
            "] rcon_password hunter2",
            "Authorization: Bearer abc",
            "rcon said zq9 aloud",
            "again",
            "again",
            "done",
        ];
        let log = log_of(lines.into_iter(), "zq9", ALL);
        assert_eq!(
            log,
            "] rcon_password [removed]\nAuthorization [removed]\n\
             rcon said [removed] aloud\nagain (x2)\ndone\n"
        );
        let many: Vec<String> = (0..MESSAGE.lines + 5)
            .map(|n| format!("line {n}"))
            .collect();
        let log = log_of(many.iter().map(String::as_str), "", MESSAGE);
        assert_eq!(log.lines().count(), MESSAGE.lines);
        assert!(log.starts_with("line 5\n"), "{log}");
        let long = "a".repeat(MESSAGE.line_bytes + 1);
        assert!(log_of([&*long].into_iter(), "", MESSAGE).ends_with("(cut)\n"));
        assert_eq!(log_of([&*long].into_iter(), "", ALL), long + "\n");
    }
}
