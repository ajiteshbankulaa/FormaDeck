//! Small crate-internal helpers shared by the patcher, skills, and workflows modules.

use std::path::{Path, PathBuf};

use uiflow_core::{CoreError, CoreResult};

/// Wrap an I/O error with the path that caused it while keeping its `ErrorKind`.
pub(crate) fn io_context(path: &Path, err: std::io::Error) -> CoreError {
    CoreError::Io(std::io::Error::new(
        err.kind(),
        format!("{}: {err}", path.display()),
    ))
}

/// Current wall-clock time in milliseconds since the Unix epoch.
pub(crate) fn now_unix_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Current UTC time as an RFC 3339 timestamp with second precision.
pub(crate) fn now_rfc3339() -> String {
    unix_secs_to_rfc3339(now_unix_millis() / 1000)
}

/// Convert Unix epoch seconds to `YYYY-MM-DDTHH:MM:SSZ` (UTC).
pub(crate) fn unix_secs_to_rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let second_of_day = secs % 86_400;
    let hour = second_of_day / 3_600;
    let minute = (second_of_day % 3_600) / 60;
    let second = second_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Resolve the user's home directory (`HOME` first, then `USERPROFILE`).
pub(crate) fn home_dir() -> CoreResult<PathBuf> {
    let home = std::env::var("HOME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            std::env::var("USERPROFILE")
                .ok()
                .filter(|v| !v.trim().is_empty())
        });
    match home {
        Some(value) => Ok(PathBuf::from(value.trim())),
        None => Err(CoreError::NotFound(
            "could not determine the user home directory (HOME / USERPROFILE are unset)".into(),
        )),
    }
}

/// Resolve `~/.uiflow` (overridable with the `UIFLOW_HOME` environment variable).
pub(crate) fn default_uiflow_root() -> CoreResult<PathBuf> {
    let override_home = std::env::var("UIFLOW_HOME")
        .ok()
        .filter(|v| !v.trim().is_empty());
    match override_home {
        Some(value) => Ok(PathBuf::from(value.trim())),
        None => Ok(home_dir()?.join(".uiflow")),
    }
}

/// Split text into lines with byte offsets: `(line_start, content_end, content)`.
///
/// `content` excludes the trailing `\n` and `\r\n`; `content_end` is the byte offset
/// just past `content` (before the line terminator).
pub(crate) fn line_spans(text: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for chunk in text.split_inclusive('\n') {
        let without_lf = chunk.strip_suffix('\n').unwrap_or(chunk);
        let content = without_lf.strip_suffix('\r').unwrap_or(without_lf);
        let content_end = start + content.len();
        out.push((start, content_end, content));
        start += chunk.len();
    }
    out
}

/// Byte bounds of a leading YAML frontmatter block: `(inner_start, inner_end, body_start)`.
///
/// The block must start on the first line with `---` and end with a line containing only
/// `---`. `inner_start..inner_end` covers the frontmatter lines (without the delimiters),
/// and `body_start` is the byte offset where the body begins (after the closing line's
/// terminator).
pub(crate) fn frontmatter_bounds(text: &str) -> Option<(usize, usize, usize)> {
    let lines = line_spans(text);
    if lines.is_empty() || lines[0].2.trim() != "---" {
        return None;
    }
    let closing = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, (_, _, content))| content.trim() == "---")
        .map(|(idx, _)| idx)?;
    let inner_start = if lines.len() > 1 {
        lines[1].0
    } else {
        lines[0].1
    };
    let inner_end = lines[closing].0;
    let body_start = if closing + 1 < lines.len() {
        lines[closing + 1].0
    } else {
        text.len()
    };
    Some((inner_start, inner_end, body_start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_conversion_matches_known_timestamps() {
        assert_eq!(unix_secs_to_rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(unix_secs_to_rfc3339(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(unix_secs_to_rfc3339(1_798_214_400), "2026-12-25T16:00:00Z");
    }

    #[test]
    fn frontmatter_bounds_handles_lf_and_crlf() {
        let lf = "---\nname: demo\n---\nbody\n";
        let (a, b, c) = frontmatter_bounds(lf).expect("frontmatter");
        assert_eq!(&lf[a..b], "name: demo\n");
        assert_eq!(&lf[c..], "body\n");

        let crlf = "---\r\nname: demo\r\n---\r\nbody";
        let (_, _, c) = frontmatter_bounds(crlf).expect("frontmatter");
        assert_eq!(&crlf[c..], "body");

        assert!(frontmatter_bounds("---\nno closing").is_none());
        assert!(frontmatter_bounds("plain body").is_none());
    }
}
