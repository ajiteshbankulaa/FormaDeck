//! Filesystem layout and IPC endpoint resolution for the FormaDeck CLI and daemon.

use std::env;
use std::path::{Path, PathBuf};

use uiflow_adapters::terminals::patchkit::{env_dirs_from_env, EnvDirs, Platform};
use uiflow_core::{CoreError, CoreResult};

/// Unix domain socket file name inside `<uiflow_home>/state/`.
pub const IPC_SOCKET_FILE: &str = "uiflowd.sock";
/// Prefix for the Windows named-pipe endpoint derived from `UIFLOW_HOME`.
pub const PIPE_NAME_PREFIX: &str = r"\\.\pipe\formadeck-uiflowd-";
/// Default loopback control API address (mirrors `uiflow_control::DEFAULT_CONTROL_ADDR`).
pub const DEFAULT_CONTROL_FALLBACK: &str = "127.0.0.1:17777";

/// Resolve the user's home directory (`HOME`, then `USERPROFILE`, then `HOMEDRIVE`+`HOMEPATH`).
pub fn user_home() -> CoreResult<PathBuf> {
    if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(home));
    }
    if let Some(profile) = env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(profile));
    }
    let drive = env::var_os("HOMEDRIVE").filter(|v| !v.is_empty());
    let path = env::var_os("HOMEPATH").filter(|v| !v.is_empty());
    if let (Some(drive), Some(path)) = (drive, path) {
        let mut joined = PathBuf::from(drive);
        joined.push(PathBuf::from(path));
        return Ok(joined);
    }
    Err(CoreError::Validation(
        "cannot determine the user home directory; set HOME or UIFLOW_HOME".into(),
    ))
}

/// Make `path` absolute relative to the current directory.
pub fn absolutize(path: &Path) -> CoreResult<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(env::current_dir()?.join(path))
    }
}

/// Deterministic adapter directories rooted at an arbitrary home directory.
///
/// Mirrors [`env_dirs_from_env`] but ignores the process environment, which
/// keeps tests hermetic. Commands always use [`env_dirs_from_env`] so real
/// `XDG_CONFIG_HOME` / `APPDATA` overrides keep working.
pub fn adapter_env_dirs_for_home(home: &Path) -> EnvDirs {
    EnvDirs {
        home: home.to_path_buf(),
        config_home: home.join(".config"),
        app_data: home.join("AppData").join("Roaming"),
        local_app_data: home.join("AppData").join("Local"),
        platform: Platform::current(),
    }
}

/// Normalize an IPC endpoint override.
///
/// On Windows, bare pipe names become `\\.\pipe\<name>`. On Unix, the path is
/// trimmed but otherwise unchanged.
pub fn normalize_endpoint(raw: &str) -> String {
    let trimmed = raw.trim();
    #[cfg(windows)]
    {
        if trimmed.starts_with(r"\\.\pipe\") {
            trimmed.to_string()
        } else {
            format!(r"\\.\pipe\{trimmed}")
        }
    }
    #[cfg(not(windows))]
    {
        trimmed.to_string()
    }
}

/// Default IPC endpoint for this platform, honoring `UIFLOW_IPC_ENDPOINT`.
pub fn default_endpoint_for(paths: &AppPaths) -> String {
    if let Some(value) = env::var_os("UIFLOW_IPC_ENDPOINT").filter(|v| !v.is_empty()) {
        return normalize_endpoint(&PathBuf::from(value).to_string_lossy());
    }
    platform_default_endpoint(paths)
}

#[cfg(unix)]
fn platform_default_endpoint(paths: &AppPaths) -> String {
    paths.socket_path().to_string_lossy().into_owned()
}

#[cfg(windows)]
fn platform_default_endpoint(paths: &AppPaths) -> String {
    let digest = uiflow_core::sha256_hex(paths.uiflow_home().to_string_lossy().as_bytes());
    format!("{PIPE_NAME_PREFIX}{}", &digest[..16])
}

#[cfg(not(any(unix, windows)))]
fn platform_default_endpoint(paths: &AppPaths) -> String {
    paths.socket_path().to_string_lossy().into_owned()
}

/// FormaDeck home layout (`UIFLOW_HOME` or `~/.uiflow`) plus the user home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    uiflow_home: PathBuf,
    user_home: PathBuf,
}

impl AppPaths {
    pub fn new(
        uiflow_home: impl Into<PathBuf>,
        user_home: impl Into<PathBuf>,
    ) -> Self {
        Self {
            uiflow_home: uiflow_home.into(),
            user_home: user_home.into(),
        }
    }

    /// Resolve paths from an explicit `--home` override, `UIFLOW_HOME`, or `~/.uiflow`.
    pub fn discover(home_override: Option<&Path>) -> CoreResult<Self> {
        let user_home = match user_home() {
            Ok(home) => home,
            Err(err) => match home_override {
                Some(path) => path
                    .parent()
                    .map(Path::to_path_buf)
                    .ok_or(err)?,
                None => return Err(err),
            },
        };
        let uiflow_home = match home_override {
            Some(path) => absolutize(path)?,
            None => match env::var_os("UIFLOW_HOME").filter(|v| !v.is_empty()) {
                Some(value) => absolutize(&PathBuf::from(value))?,
                None => user_home.join(".uiflow"),
            },
        };
        Ok(Self {
            uiflow_home,
            user_home,
        })
    }

    pub fn uiflow_home(&self) -> &Path {
        &self.uiflow_home
    }

    pub fn user_home(&self) -> &Path {
        &self.user_home
    }

    pub fn state_dir(&self) -> PathBuf {
        self.uiflow_home.join("state")
    }

    pub fn audit_dir(&self) -> PathBuf {
        self.uiflow_home.join("audit")
    }

    pub fn audit_ledger(&self) -> PathBuf {
        self.audit_dir().join("ledger.jsonl")
    }

    pub fn token_path(&self) -> PathBuf {
        self.state_dir().join("token")
    }

    pub fn admin_token_path(&self) -> PathBuf {
        self.state_dir().join("admin-token")
    }

    pub fn daemon_state_file(&self) -> PathBuf {
        self.state_dir().join("daemon.json")
    }

    pub fn active_pack_file(&self) -> PathBuf {
        self.state_dir().join("active-pack.json")
    }

    pub fn workspace_state_file(&self) -> PathBuf {
        self.state_dir().join("workspace.json")
    }

    pub fn offline_events_file(&self) -> PathBuf {
        self.state_dir().join("events.jsonl")
    }

    /// Unix domain socket path (ignored on Windows, where named pipes are used).
    pub fn socket_path(&self) -> PathBuf {
        self.state_dir().join(IPC_SOCKET_FILE)
    }

    pub fn policy_file(&self) -> PathBuf {
        self.uiflow_home.join("policy").join("org-policy.json")
    }

    pub fn trust_file(&self) -> PathBuf {
        self.uiflow_home.join("trust.json")
    }

    pub fn packs_dir(&self) -> PathBuf {
        self.uiflow_home.join("packs")
    }

    pub fn themes_dir(&self) -> PathBuf {
        self.uiflow_home.join("themes")
    }

    pub fn workflows_dir(&self) -> PathBuf {
        self.uiflow_home.join("workflows")
    }

    pub fn avatars_dir(&self) -> PathBuf {
        self.uiflow_home.join("avatars")
    }

    pub fn exports_dir(&self) -> PathBuf {
        self.uiflow_home.join("exports")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.uiflow_home.join("backups")
    }

    pub fn agent_backups_dir(&self) -> PathBuf {
        self.backups_dir().join("agent-applies")
    }

    pub fn applies_dir(&self) -> PathBuf {
        self.state_dir().join("applies")
    }

    pub fn staging_dir(&self) -> PathBuf {
        self.state_dir().join("staging")
    }

    pub fn daemon_default_endpoint(&self) -> String {
        default_endpoint_for(self)
    }
}

/// Everything a CLI command or daemon needs to locate files, adapters, packs, and IPC.
#[derive(Debug, Clone)]
pub struct RuntimeEnv {
    pub paths: AppPaths,
    pub adapter_dirs: EnvDirs,
    pub bundled_packs_dir: PathBuf,
    pub endpoint: String,
}

impl RuntimeEnv {
    /// Discover the runtime environment from CLI arguments and the process environment.
    pub fn discover(
        home_override: Option<&Path>,
        ipc_override: Option<&str>,
        packs_override: Option<&Path>,
    ) -> CoreResult<Self> {
        let paths = AppPaths::discover(home_override)?;
        let adapter_dirs = env_dirs_from_env();
        let bundled_packs_dir = packs_override
            .map(Path::to_path_buf)
            .or_else(|| {
                env::var_os("UIFLOW_PACKS_DIR")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            })
            .unwrap_or_else(uiflow_assets::bundled_packs_dir);
        let endpoint = ipc_override
            .map(normalize_endpoint)
            .unwrap_or_else(|| paths.daemon_default_endpoint());
        Ok(Self {
            paths,
            adapter_dirs,
            bundled_packs_dir,
            endpoint,
        })
    }

    /// Explicit constructor for tests and embedders.
    pub fn new(
        paths: AppPaths,
        adapter_dirs: EnvDirs,
        bundled_packs_dir: impl Into<PathBuf>,
        endpoint: impl Into<String>,
    ) -> Self {
        Self {
            paths,
            adapter_dirs,
            bundled_packs_dir: bundled_packs_dir.into(),
            endpoint: endpoint.into(),
        }
    }

    /// Hermetic environment rooted at `uiflow_home` and `user_home` using the bundled packs.
    pub fn for_home(
        uiflow_home: impl Into<PathBuf>,
        user_home: impl Into<PathBuf>,
        endpoint: impl Into<String>,
    ) -> Self {
        let user_home = user_home.into();
        let adapter_dirs = adapter_env_dirs_for_home(&user_home);
        Self::new(
            AppPaths::new(uiflow_home, user_home),
            adapter_dirs,
            uiflow_assets::bundled_packs_dir(),
            endpoint,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_defaults_are_platform_specific() {
        let paths = AppPaths::new(
            if cfg!(windows) { r"C:\tmp\home\.uiflow" } else { "/tmp/home/.uiflow" },
            if cfg!(windows) { r"C:\tmp\home" } else { "/tmp/home" },
        );
        let endpoint = default_endpoint_for(&paths);
        if cfg!(windows) {
            assert!(endpoint.starts_with(r"\\.\pipe\formadeck-uiflowd-"));
            assert_eq!(normalize_endpoint("demo"), r"\\.\pipe\demo");
        } else {
            assert!(endpoint.ends_with("uiflowd.sock"));
            assert_eq!(normalize_endpoint(" /tmp/x.sock "), "/tmp/x.sock");
        }
    }

    #[test]
    fn adapter_dirs_follow_home() {
        let home = if cfg!(windows) { PathBuf::from(r"C:\Users\demo") } else { PathBuf::from("/home/demo") };
        let dirs = adapter_env_dirs_for_home(&home);
        assert_eq!(dirs.home, home);
        assert_eq!(dirs.config_home, home.join(".config"));
        assert_eq!(dirs.app_data, home.join("AppData").join("Roaming"));
        assert_eq!(dirs.local_app_data, home.join("AppData").join("Local"));
    }
}
