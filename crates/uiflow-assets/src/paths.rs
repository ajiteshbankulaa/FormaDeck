//! Cross-platform path guards used by importers, pack loading, and archive extraction.

use std::path::{Path, PathBuf};

use crate::error::{AssetsError, AssetsResult};

/// Validate a relative, forward-slash path and return it as a platform path.
///
/// Rejects absolute paths, backslashes, drive/stream colons, control characters,
/// empty, `.` and `..` components, Windows-unsafe trailing dots or spaces, and
/// Windows reserved device names.
pub fn ensure_safe_relative_path(raw: &str) -> AssetsResult<PathBuf> {
    let bad = || AssetsError::UnsafePath(raw.to_string());
    if raw.is_empty() || raw.len() > 1024 {
        return Err(bad());
    }
    if raw.starts_with('/') || raw.contains('\\') || raw.contains(':') || raw.contains('\0') {
        return Err(bad());
    }
    if raw.chars().any(char::is_control) {
        return Err(bad());
    }
    let mut out = PathBuf::new();
    for component in raw.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.len() > 255
            || component.ends_with('.')
            || component.ends_with(' ')
            || component.starts_with(' ')
            || is_windows_reserved(component)
        {
            return Err(bad());
        }
        out.push(component);
    }
    if out.as_os_str().is_empty() {
        return Err(bad());
    }
    Ok(out)
}

/// Resolve `raw` under `root` after [`ensure_safe_relative_path`] validation.
pub fn resolve_under(root: &Path, raw: &str) -> AssetsResult<PathBuf> {
    Ok(root.join(ensure_safe_relative_path(raw)?))
}

/// Validate a single bare file name (no directory separators, no traversal).
pub fn ensure_bare_filename(raw: &str) -> AssetsResult<&str> {
    let bad = || AssetsError::UnsafePath(raw.to_string());
    if raw.is_empty()
        || raw.len() > 255
        || raw == "."
        || raw == ".."
        || raw.contains('/')
        || raw.contains('\\')
        || raw.contains(':')
        || raw.contains('\0')
        || raw.chars().any(char::is_control)
        || raw.ends_with('.')
        || raw.ends_with(' ')
        || is_windows_reserved(raw)
    {
        return Err(bad());
    }
    Ok(raw)
}

/// True when `component` names a reserved Windows device (CON, NUL, COM1..9, ...).
pub fn is_windows_reserved(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let bytes = stem.as_bytes();
    if bytes.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) {
        return bytes[3].is_ascii_digit() && bytes[3] != b'0';
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_windows_console_device_names() {
        for name in [
            "CONIN$",
            "conin$",
            "CONOUT$",
            "CONOUT$.txt",
            "CON",
            "nul.log",
            "COM1",
            "lpt9.json",
        ] {
            assert!(is_windows_reserved(name), "{name} must be reserved");
            assert!(ensure_safe_relative_path(&format!("dir/{name}")).is_err());
        }
        assert!(ensure_bare_filename("CONIN$").is_err());
        assert!(!is_windows_reserved("CONIN"));
        assert!(!is_windows_reserved("COM0"));
        assert!(!is_windows_reserved("console.txt"));
    }
}
