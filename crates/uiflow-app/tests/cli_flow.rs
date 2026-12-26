//! End-to-end tests for the `uiflow` CLI and `uiflowd` daemon.
//!
//! Each test spawns the real binaries against a hermetic temporary home
//! (`UIFLOW_HOME`, `HOME`/`USERPROFILE`, `XDG_CONFIG_HOME`, `APPDATA`,
//! `LOCALAPPDATA`) so the developer's real `~/.uiflow`, terminal configs, and
//! agent hooks are never touched.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use uiflow_app::export::read_encrypted_export;
use uiflow_app::ipc::{ipc_call, ipc_call_wait, IpcError, POLICY_DENIED};
use uiflow_core::testing::sample_signed_org_policy;
use uiflow_core::OrgPolicy;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TestHome {
    root: PathBuf,
    uiflow_home: PathBuf,
    user_home: PathBuf,
}

struct DaemonGuard {
    child: Child,
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Best-effort `uiflow daemon stop` on drop so a failed assertion never leaves
/// an orphaned daemon behind (the CLI-start test has no `Child` handle).
struct CliDaemonGuard<'a> {
    home: &'a TestHome,
}

impl Drop for CliDaemonGuard<'_> {
    fn drop(&mut self) {
        let _ = self.home.uiflow(&["daemon", "stop"], &[]);
    }
}

impl TestHome {
    fn new(label: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let root = env::temp_dir().join(format!(
            "uiflow-e2e-{label}-{}-{seq}-{nanos}",
            std::process::id()
        ));
        let user_home = root.join("home");
        let uiflow_home = root.join("uiflow-home");
        fs::create_dir_all(&user_home).expect("create user home");
        fs::create_dir_all(&uiflow_home).expect("create uiflow home");
        Self {
            root,
            uiflow_home,
            user_home,
        }
    }

    fn cleanup(self) {
        let _ = fs::remove_dir_all(&self.root);
    }

    fn apply_env(&self, cmd: &mut Command) {
        for (key, _) in env::vars_os() {
            let key_lossy = key.to_string_lossy();
            if key_lossy.starts_with("UIFLOW") {
                cmd.env_remove(&key);
            }
        }
        cmd.env("UIFLOW_HOME", &self.uiflow_home);
        cmd.env("HOME", &self.user_home);
        cmd.env("USERPROFILE", &self.user_home);
        cmd.env("XDG_CONFIG_HOME", self.user_home.join(".config"));
        cmd.env("APPDATA", self.user_home.join("AppData").join("Roaming"));
        cmd.env("LOCALAPPDATA", self.user_home.join("AppData").join("Local"));
        cmd.env("RUST_LOG", "info");
    }

    fn uiflow(&self, args: &[&str], extra_env: &[(&str, &str)]) -> Output {
        // Capture stdout/stderr through files instead of pipes. On Windows a
        // detached daemon spawned by `uiflow daemon start` inherits the CLI's
        // inheritable pipe handles, which would keep a pipe open until the
        // daemon exits (Rust's std does not restrict the inherited handle set).
        static CALL_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = CALL_SEQ.fetch_add(1, Ordering::SeqCst);
        let out_path = self.root.join(format!("cli-{}-{seq}.out", std::process::id()));
        let err_path = self.root.join(format!("cli-{}-{seq}.err", std::process::id()));
        let out_file = fs::File::create(&out_path).expect("create CLI stdout capture");
        let err_file = fs::File::create(&err_path).expect("create CLI stderr capture");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_uiflow"));
        self.apply_env(&mut cmd);
        for (key, value) in extra_env {
            cmd.env(key, value);
        }
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::from(err_file));
        let status = cmd.status().expect("spawn uiflow");
        let stdout = fs::read(&out_path).unwrap_or_default();
        let stderr = fs::read(&err_path).unwrap_or_default();
        let _ = fs::remove_file(&out_path);
        let _ = fs::remove_file(&err_path);
        Output {
            status,
            stdout,
            stderr,
        }
    }

    /// Run `uiflow --json <args>` and return `(exit_code, parsed_stdout_json)`.
    fn run_json(&self, args: &[&str]) -> (i32, Value) {
        self.run_json_env(args, &[])
    }

    fn run_json_env(&self, args: &[&str], extra_env: &[(&str, &str)]) -> (i32, Value) {
        let mut full = vec!["--json"];
        full.extend_from_slice(args);
        let output = self.uiflow(&full, extra_env);
        let code = output.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let value: Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|err| {
            panic!(
                "uiflow --json {args:?} did not print JSON ({err})\nstdout: {stdout}\nstderr: {stderr}"
            )
        });
        (code, value)
    }

    /// Adapter config root that mirrors `env_dirs_from_env()`: `APPDATA` on
    /// Windows, `XDG_CONFIG_HOME` (`.config`) elsewhere.
    fn config_home(&self) -> PathBuf {
        if cfg!(windows) {
            self.user_home.join("AppData").join("Roaming")
        } else {
            self.user_home.join(".config")
        }
    }

    fn ghostty_config_path(&self) -> PathBuf {
        self.config_home().join("ghostty").join("config")
    }

    fn ghostty_managed_path(&self) -> PathBuf {
        self.config_home()
            .join("formadeck")
            .join("ghostty")
            .join("ghostty.conf")
    }

    fn claude_dir(&self) -> PathBuf {
        self.user_home.join(".claude")
    }

    fn claude_settings_path(&self) -> PathBuf {
        self.claude_dir().join("settings.json")
    }

    fn claude_statusline_path(&self) -> PathBuf {
        self.claude_dir().join("uiflow-statusline.sh")
    }

    fn write_ghostty(&self) -> String {
        let path = self.ghostty_config_path();
        fs::create_dir_all(path.parent().expect("ghostty config parent")).expect("mkdir ghostty");
        let original = "font-size = 13\nbackground-opacity = 0.95\n".to_string();
        fs::write(&path, &original).expect("write ghostty config");
        original
    }

    fn write_claude(&self) -> String {
        let path = self.claude_settings_path();
        fs::create_dir_all(path.parent().expect("claude parent")).expect("mkdir .claude");
        let original = "{\n  \"theme\": \"dark\",\n  \"customKey\": true\n}\n".to_string();
        fs::write(&path, &original).expect("write claude settings");
        original
    }

    fn active_pack_file(&self) -> PathBuf {
        self.uiflow_home.join("state").join("active-pack.json")
    }

    fn workspace_file(&self) -> PathBuf {
        self.uiflow_home.join("state").join("workspace.json")
    }

    fn daemon_endpoint(&self) -> String {
        #[cfg(windows)]
        {
            let digest = uiflow_core::sha256_hex(self.uiflow_home.to_string_lossy().as_bytes());
            format!(r"\\.\pipe\formadeck-uiflowd-{}", &digest[..16])
        }
        #[cfg(not(windows))]
        {
            self.uiflow_home
                .join("state")
                .join("uiflowd.sock")
                .to_string_lossy()
                .into_owned()
        }
    }

    fn spawn_daemon(&self, extra_args: &[&str]) -> DaemonGuard {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_uiflowd"));
        self.apply_env(&mut cmd);
        let log_path = self.root.join("daemon-stderr.log");
        let out = fs::File::create(&log_path).expect("create daemon log");
        let err = out.try_clone().expect("clone daemon log handle");
        cmd.arg("--headless")
            .args(["--control-addr", "127.0.0.1:0"])
            .args(extra_args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err));
        let child = cmd.spawn().expect("spawn uiflowd");
        DaemonGuard { child }
    }

    fn write_policy(&self, name: &str, policy: &OrgPolicy) -> PathBuf {
        let path = self.root.join(name);
        let text = serde_json::to_string_pretty(policy).expect("serialize policy");
        fs::write(&path, text).expect("write policy");
        path
    }
}

fn write_skill(uiflow_home: &Path, name: &str) {
    let dir = uiflow_home.join("skills").join(name);
    fs::create_dir_all(&dir).expect("mkdir skill dir");
    fs::write(
        dir.join("SKILL.md"),
        format!(
            "---\nname: {name}\ndescription: Focused build loop for tests\n---\n\n# {name}\n\nKeep changes small and verify each step.\n"
        ),
    )
    .expect("write SKILL.md");
}

async fn wait_ready(endpoint: &str) -> Value {
    match ipc_call_wait(
        endpoint,
        "daemon.ping",
        json!({}),
        Duration::from_secs(15),
        Duration::from_millis(600),
    )
    .await
    {
        Ok(value) => value,
        Err(err) => panic!("daemon at {endpoint} did not become ready: {err:?}"),
    }
}

#[test]
fn doctor_reports_contract_surfaces_without_writes() {
    let home = TestHome::new("doctor");
    home.write_ghostty();

    let (code, value) = home.run_json(&["doctor"]);
    assert_eq!(code, 0, "doctor output: {value}");
    assert_eq!(value["ok"], true, "doctor output: {value}");
    assert_eq!(value["adapters"]["total"], 16);
    assert!(value["adapters"]["detected"].as_u64().unwrap_or(0) >= 1);
    assert!(
        value["packs"].as_array().map(Vec::len).unwrap_or(0) >= 5,
        "doctor output: {value}"
    );
    assert_eq!(value["policy"]["state"], "unconfigured");
    assert_eq!(value["audit"]["ok"], true);
    assert_eq!(value["daemon"]["running"], false);
    assert!(value["uiflow_home"]
        .as_str()
        .unwrap_or("")
        .eq_ignore_ascii_case(&home.uiflow_home.to_string_lossy()));

    // Doctor is read-only: no active pack, no audit ledger, no daemon state.
    assert!(!home.active_pack_file().exists());
    assert!(!home.uiflow_home.join("audit").join("ledger.jsonl").exists());
    assert!(!home.uiflow_home.join("state").join("daemon.json").exists());
    home.cleanup();
}

#[test]
fn diff_and_dry_run_never_write() {
    let home = TestHome::new("diff-dry");
    let ghostty_before = home.write_ghostty();
    let claude_before = home.write_claude();

    let (code, diff) = home.run_json(&["diff", "anime-sakura"]);
    assert_eq!(code, 0, "diff output: {diff}");
    assert_eq!(diff["pack"]["id"], "anime-sakura");
    let targets = diff["targets"].as_array().expect("targets array");
    let ghostty = targets
        .iter()
        .find(|target| target["adapter_id"] == "terminal.ghostty")
        .expect("ghostty target in diff");
    assert_eq!(ghostty["status"], "would_apply");
    assert_eq!(ghostty["detected"], true);
    assert!(ghostty["preview"]
        .as_str()
        .unwrap_or("")
        .contains("formadeck"));
    let claude = targets
        .iter()
        .find(|target| target["adapter_id"] == "claude-code")
        .expect("claude target in diff");
    assert_eq!(claude["status"], "would_apply");
    assert_eq!(
        targets
            .iter()
            .filter(|target| target["status"] == "not_detected")
            .count(),
        targets.len() - 2
    );

    let (code, dry) = home.run_json(&["apply", "anime-sakura", "--dry-run"]);
    assert_eq!(code, 0, "dry-run output: {dry}");
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["changed"], true);
    assert_eq!(dry["tx_id"], Value::Null);
    assert_eq!(dry["files_written"].as_array().map(Vec::len), Some(0));
    let dry_ghostty = dry["targets"]
        .as_array()
        .expect("targets array")
        .iter()
        .find(|target| target["adapter_id"] == "terminal.ghostty")
        .expect("ghostty target in dry-run");
    assert_eq!(dry_ghostty["status"], "would_apply");

    // Nothing changed on disk.
    assert_eq!(fs::read_to_string(home.ghostty_config_path()).unwrap(), ghostty_before);
    assert_eq!(fs::read_to_string(home.claude_settings_path()).unwrap(), claude_before);
    assert!(!home.ghostty_managed_path().exists());
    assert!(!home.active_pack_file().exists());
    assert!(!home.uiflow_home.join("packs").join("anime-sakura").exists());
    assert!(!home.uiflow_home.join("audit").join("ledger.jsonl").exists());
    home.cleanup();
}

#[test]
fn apply_undo_round_trip_for_terminals_editors_and_agents() {
    let home = TestHome::new("apply-undo");
    let ghostty_before = home.write_ghostty();
    let claude_before = home.write_claude();

    let (code, report) = home.run_json(&["apply", "anime-sakura"]);
    assert_eq!(code, 0, "apply output: {report}");
    assert_eq!(report["pack_id"], "anime-sakura");
    assert_eq!(report["changed"], true);
    let tx_id = report["tx_id"]
        .as_str()
        .expect("transaction id after apply")
        .to_string();
    assert!(tx_id.starts_with("tx-"), "tx id: {tx_id}");

    let targets = report["targets"].as_array().expect("targets");
    let status_for = |adapter: &str| -> String {
        targets
            .iter()
            .find(|target| target["adapter_id"] == adapter)
            .unwrap_or_else(|| panic!("missing target {adapter}"))["status"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };
    assert_eq!(status_for("terminal.ghostty"), "applied");
    assert_eq!(status_for("claude-code"), "applied");

    let files_written: Vec<String> = report["files_written"]
        .as_array()
        .expect("files_written")
        .iter()
        .map(|value| value.as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        files_written.iter().any(|f| f.ends_with(".claude/settings.json")),
        "files_written: {files_written:?}"
    );
    assert!(
        files_written.iter().any(|f| f.ends_with("ghostty/config")),
        "files_written: {files_written:?}"
    );

    // Terminal config now includes the managed block; managed artifacts exist.
    let ghostty_after = fs::read_to_string(home.ghostty_config_path()).unwrap();
    assert_ne!(ghostty_after, ghostty_before);
    assert!(ghostty_after.contains("font-size = 13"));
    assert!(ghostty_after.contains("formadeck"));
    assert!(home.ghostty_managed_path().exists());

    // Claude settings carry the managed theme + statusline; script is present.
    let claude_after = fs::read_to_string(home.claude_settings_path()).unwrap();
    assert_ne!(claude_after, claude_before);
    assert!(claude_after.contains("customKey"));
    assert!(claude_after.to_lowercase().contains("formadeck"));
    assert!(home.claude_statusline_path().exists());

    // State sidecars exist.
    let active: Value =
        serde_json::from_str(&fs::read_to_string(home.active_pack_file()).unwrap()).unwrap();
    assert_eq!(active["pack_id"], "anime-sakura");
    let apply_record = home
        .uiflow_home
        .join("state")
        .join("applies")
        .join(format!("{tx_id}.json"));
    assert!(apply_record.exists(), "apply record missing: {apply_record:?}");
    assert!(home.uiflow_home.join("packs").join("anime-sakura").join("theme.v1.json").exists());

    // Blanket second apply is a no-op.
    let (code, second) = home.run_json(&["apply", "anime-sakura"]);
    assert_eq!(code, 0, "second apply output: {second}");
    assert_eq!(second["changed"], false);
    assert_eq!(second["tx_id"], Value::Null);

    // Audit chain verifies and records the apply.
    let (code, audit) = home.run_json(&["audit", "verify"]);
    assert_eq!(code, 0, "audit output: {audit}");
    assert_eq!(audit["ok"], true);
    assert!(audit["entries"].as_u64().unwrap_or(0) >= 2);

    // Undo restores every original byte.
    let (code, undo) = home.run_json(&["undo", &tx_id]);
    assert_eq!(code, 0, "undo output: {undo}");
    assert_eq!(undo["tx_id"], tx_id.as_str());
    assert_eq!(undo["already_rolled_back"], false);
    assert!(undo["restored"]
        .as_array()
        .expect("restored")
        .iter()
        .any(|value| value.as_str().unwrap_or("").ends_with("ghostty/config")));
    assert!(undo["agent_restored"]
        .as_array()
        .expect("agent_restored")
        .iter()
        .any(|value| value.as_str().unwrap_or("").ends_with(".claude/settings.json")));
    assert_eq!(fs::read_to_string(home.ghostty_config_path()).unwrap(), ghostty_before);
    assert_eq!(fs::read_to_string(home.claude_settings_path()).unwrap(), claude_before);
    assert!(!home.claude_statusline_path().exists());
    assert!(!home.ghostty_managed_path().exists());
    assert!(!home.active_pack_file().exists());
    assert!(!apply_record.exists());

    // Undo is idempotent and reports the rollback.
    let (code, again) = home.run_json(&["undo", &tx_id]);
    assert_eq!(code, 0, "second undo output: {again}");
    assert_eq!(again["already_rolled_back"], true);

    // Audit chain still valid after apply + undo.
    let (code, audit) = home.run_json(&["audit", "verify"]);
    assert_eq!(code, 0);
    assert_eq!(audit["ok"], true);
    home.cleanup();
}

#[test]
fn apply_headless_skips_agents_but_keeps_terminals() {
    let home = TestHome::new("headless-apply");
    let _ghostty_before = home.write_ghostty();
    let claude_before = home.write_claude();

    let (code, report) = home.run_json(&["apply", "anime-sakura", "--headless"]);
    assert_eq!(code, 0, "headless apply output: {report}");
    assert_eq!(report["changed"], true);
    assert_eq!(report["headless"], true);
    let targets = report["targets"].as_array().expect("targets");
    let ghostty = targets
        .iter()
        .find(|target| target["adapter_id"] == "terminal.ghostty")
        .expect("ghostty target");
    assert_eq!(ghostty["status"], "applied");
    let claude = targets
        .iter()
        .find(|target| target["adapter_id"] == "claude-code")
        .expect("claude target");
    assert_eq!(claude["status"], "skipped");

    // Agents untouched; terminal + state applied.
    assert_eq!(fs::read_to_string(home.claude_settings_path()).unwrap(), claude_before);
    assert!(!home.claude_statusline_path().exists());
    assert!(fs::read_to_string(home.ghostty_config_path())
        .unwrap()
        .contains("formadeck"));
    assert!(home.active_pack_file().exists());
    home.cleanup();
}

#[test]
fn apply_enforces_signed_org_policy_and_fails_closed() {
    let home = TestHome::new("policy");
    let ghostty_before = home.write_ghostty();

    // 1. Valid signed policy that allows terminal/editor/agent targets.
    let (allowed, sk) = sample_signed_org_policy();
    let allowed_path = home.write_policy("allowed-policy.json", &allowed);
    let allowed_arg = allowed_path.to_string_lossy().into_owned();
    let (code, report) = home.run_json(&["apply", "minimal-ink", "--policy", &allowed_arg]);
    assert_eq!(code, 0, "policy-allowed apply output: {report}");
    assert_eq!(report["changed"], true);
    assert_eq!(report["policy"]["state"], "active");
    assert_eq!(report["policy"]["policy_id"], "acme-hootl-2026");
    assert_eq!(report["policy"]["org_id"], "acme-corp");
    assert_eq!(report["audit_required"], true);
    let ghostty_after = fs::read_to_string(home.ghostty_config_path()).unwrap();
    assert!(ghostty_after.contains("formadeck"));
    let (code, undo) = home.run_json(&["undo"]);
    assert_eq!(code, 0, "undo output: {undo}");
    assert_eq!(fs::read_to_string(home.ghostty_config_path()).unwrap(), ghostty_before);

    // 2. Signed policy that only allows editor targets denies the terminal target
    //    and writes nothing (all-or-nothing preflight).
    let (mut editor_only, sk2) = sample_signed_org_policy();
    editor_only.policy_id = "acme-editor-only-2026".into();
    editor_only.autonomy_ceiling.allowed_targets = vec!["editor".into()];
    editor_only
        .sign_with_key("acme-root-2026", &sk2)
        .expect("re-sign policy");
    let deny_path = home.write_policy("deny-policy.json", &editor_only);
    let deny_arg = deny_path.to_string_lossy().into_owned();
    let (code, denied) = home.run_json(&["apply", "minimal-ink", "--policy", &deny_arg]);
    assert_ne!(code, 0, "denied apply should fail: {denied}");
    assert_eq!(denied["ok"], false);
    let message = denied["error"].as_str().unwrap_or("").to_lowercase();
    assert!(
        message.contains("policy") || message.contains("denied"),
        "unexpected denial error: {denied}"
    );
    assert_eq!(fs::read_to_string(home.ghostty_config_path()).unwrap(), ghostty_before);
    assert!(!home.active_pack_file().exists());
    assert!(!home.ghostty_managed_path().exists());

    // 3. Tampered policy (signature no longer matches) fails closed even though
    //    its rules would otherwise allow the apply.
    let mut tampered = allowed.clone();
    tampered.policy_id = "acme-tampered-2026".into();
    let tampered_path = home.write_policy("tampered-policy.json", &tampered);
    let tampered_arg = tampered_path.to_string_lossy().into_owned();
    let (code, failed) = home.run_json(&["apply", "minimal-ink", "--policy", &tampered_arg]);
    assert_ne!(code, 0, "tampered policy apply should fail: {failed}");
    assert_eq!(failed["ok"], false);
    assert_eq!(fs::read_to_string(home.ghostty_config_path()).unwrap(), ghostty_before);

    // 4. Dry-run stays read-only even when the policy denies a target.
    let (code, dry) = home.run_json(&["apply", "minimal-ink", "--dry-run", "--policy", &deny_arg]);
    assert_eq!(code, 0, "dry-run with denied target: {dry}");
    assert_eq!(dry["dry_run"], true);
    let ghostty = dry["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .find(|target| target["adapter_id"] == "terminal.ghostty")
        .expect("ghostty target");
    assert_eq!(ghostty["status"], "denied");
    assert_eq!(fs::read_to_string(home.ghostty_config_path()).unwrap(), ghostty_before);

    let _ = sk;
    home.cleanup();
}

#[test]
fn mode_switch_local_is_policy_gated_and_persisted() {
    let home = TestHome::new("mode");
    let (code, applied) = home.run_json(&["apply", "minimal-ink"]);
    assert_eq!(code, 0, "apply output: {applied}");
    assert_eq!(applied["changed"], true);

    let (code, mode) = home.run_json(&["mode", "writing"]);
    assert_eq!(code, 0, "mode output: {mode}");
    assert_eq!(mode["mode_id"], "writing");
    assert_eq!(mode["workflow_id"], "minimal-ink");
    assert_eq!(mode["theme_id"], "minimal-ink");
    assert_eq!(mode["from"], Value::Null);
    let workspace: Value =
        serde_json::from_str(&fs::read_to_string(home.workspace_file()).unwrap()).unwrap();
    assert_eq!(workspace["mode_id"], "writing");
    assert_eq!(workspace["pack_id"], "minimal-ink");

    let (code, next) = home.run_json(&["mode", "reading"]);
    assert_eq!(code, 0, "mode output: {next}");
    assert_eq!(next["mode_id"], "reading");
    assert_eq!(next["from"], "writing");

    // Unknown mode is a validation error and leaves state untouched.
    let (code, missing) = home.run_json(&["mode", "does-not-exist"]);
    assert_ne!(code, 0, "unknown mode should fail: {missing}");
    assert_eq!(missing["ok"], false);
    let workspace: Value =
        serde_json::from_str(&fs::read_to_string(home.workspace_file()).unwrap()).unwrap();
    assert_eq!(workspace["mode_id"], "reading");

    // A signed org policy at the default location is auto-discovered and
    // denies L2 mode switches whose target label is not allowed.
    let (policy, _sk) = sample_signed_org_policy();
    let policy_dir = home.uiflow_home.join("policy");
    fs::create_dir_all(&policy_dir).unwrap();
    fs::write(
        policy_dir.join("org-policy.json"),
        serde_json::to_string_pretty(&policy).unwrap(),
    )
    .unwrap();
    let (code, denied) = home.run_json(&["mode", "writing"]);
    assert_ne!(code, 0, "policy should deny mode switch: {denied}");
    assert_eq!(denied["ok"], false);
    let workspace: Value =
        serde_json::from_str(&fs::read_to_string(home.workspace_file()).unwrap()).unwrap();
    assert_eq!(workspace["mode_id"], "reading");

    let (code, doctor) = home.run_json(&["doctor"]);
    assert_eq!(code, 0);
    assert_eq!(doctor["policy"]["state"], "active");
    assert_eq!(doctor["policy"]["policy_id"], "acme-hootl-2026");

    let (code, audit) = home.run_json(&["audit", "verify"]);
    assert_eq!(code, 0);
    assert_eq!(audit["ok"], true);
    home.cleanup();
}

#[test]
fn skills_sync_projects_and_is_idempotent() {
    let home = TestHome::new("skills");
    // The skill compiler reads canonical skills from `<user home>/.uiflow`.
    write_skill(&home.user_home.join(".uiflow"), "focus-build");

    let (code, first) = home.run_json(&["skills", "sync", "--target", "claude-code"]);
    assert_eq!(code, 0, "skills sync output: {first}");
    assert_eq!(first["written"], 1);
    assert_eq!(first["unchanged"], 0);
    assert_eq!(first["targets"].as_array().map(Vec::len), Some(1));
    let projected = home
        .user_home
        .join(".claude")
        .join("skills")
        .join("focus-build")
        .join("SKILL.md");
    assert!(projected.exists(), "projected skill missing: {projected:?}");
    let content = fs::read_to_string(&projected).unwrap();
    assert!(content.contains("Focused build loop for tests"));

    let (code, second) = home.run_json(&["skills", "sync", "--target", "claude-code"]);
    assert_eq!(code, 0, "second skills sync output: {second}");
    assert_eq!(second["written"], 0);
    assert_eq!(second["unchanged"], 1);

    // Default target set covers all five agents; claude-code is unchanged now.
    let (code, all) = home.run_json(&["skills", "sync"]);
    assert_eq!(code, 0, "default skills sync output: {all}");
    assert_eq!(all["targets"].as_array().map(Vec::len), Some(5));
    assert!(
        all["unchanged"].as_u64().unwrap_or(0) >= 1,
        "claude-code projection should be unchanged: {all}"
    );

    let (code, bad) = home.run_json(&["skills", "sync", "--target", "not-an-agent"]);
    assert_ne!(code, 0, "bad target should fail: {bad}");
    home.cleanup();
}

#[test]
fn hub_import_installs_pack_and_theme_manifests() {
    let home = TestHome::new("hub-import");
    let packs_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("packs");
    let pack_src = packs_root.join("retro-amber-crt");
    let pack_arg = pack_src.to_string_lossy().into_owned();

    let (code, imported) = home.run_json(&["hub", "import", &pack_arg]);
    assert_eq!(code, 0, "hub import pack: {imported}");
    assert_eq!(imported["kind"], "pack");
    assert_eq!(imported["id"], "retro-amber-crt");
    let installed = home.uiflow_home.join("packs").join("retro-amber-crt");
    assert!(installed.join("theme.v1.json").exists());
    assert!(installed.join("workflow.v1.json").exists());

    // The imported pack is now visible to `diff`.
    let (code, diff) = home.run_json(&["diff", "retro-amber-crt"]);
    assert_eq!(code, 0, "diff imported pack: {diff}");
    assert_eq!(diff["pack"]["id"], "retro-amber-crt");

    // Single-manifest theme import.
    let theme_src = packs_root.join("minimal-ink").join("theme.v1.json");
    let theme_arg = theme_src.to_string_lossy().into_owned();
    let (code, theme) = home.run_json(&["hub", "import", &theme_arg]);
    assert_eq!(code, 0, "hub import theme: {theme}");
    assert_eq!(theme["kind"], "theme");
    assert_eq!(theme["id"], "minimal-ink");
    assert!(home
        .uiflow_home
        .join("themes")
        .join("minimal-ink.json")
        .exists());

    // Missing paths fail cleanly.
    let missing = home.root.join("no-such-pack");
    let missing_arg = missing.to_string_lossy().into_owned();
    let (code, bad) = home.run_json(&["hub", "import", &missing_arg]);
    assert_ne!(code, 0, "missing import should fail: {bad}");
    assert_eq!(bad["ok"], false);

    home.cleanup();
}

#[test]
fn export_encrypted_round_trip_excludes_secrets() {
    let home = TestHome::new("export");
    let (code, applied) = home.run_json(&["apply", "minimal-ink"]);
    assert_eq!(code, 0, "apply output: {applied}");
    write_skill(&home.uiflow_home, "focus-build");
    let secret_marker = "sk-test-secret-token-value-should-never-be-exported";
    fs::write(home.uiflow_home.join("state").join("token"), secret_marker).unwrap();

    // Unencrypted export is rejected; missing passphrase env is rejected.
    let (code, plain) = home.run_json(&["export"]);
    assert_ne!(code, 0, "unencrypted export must fail: {plain}");
    let (code, no_pass) = home.run_json(&["export", "--encrypted"]);
    assert_ne!(code, 0, "export without passphrase must fail: {no_pass}");
    assert_eq!(no_pass["ok"], false);

    let passphrase = "correct-horse-battery-staple";
    let pass_env = [("UIFLOW_EXPORT_PASSPHRASE", passphrase)];
    let (code, exported) = home.run_json_env(&["export", "--encrypted"], &pass_env);
    assert_eq!(code, 0, "export output: {exported}");
    let output_path = PathBuf::from(exported["output"].as_str().expect("export output path"));
    assert!(output_path.is_file(), "export file missing: {output_path:?}");
    assert!(exported["file_count"].as_u64().unwrap_or(0) >= 3);
    let files: Vec<String> = exported["files"]
        .as_array()
        .expect("export files")
        .iter()
        .map(|value| value.as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        files.iter().any(|file| file == "skills/focus-build/SKILL.md"),
        "export files: {files:?}"
    );
    assert!(files.iter().any(|file| file == "state/active-pack.json"), "export files: {files:?}");
    assert!(
        files.iter().any(|file| file.starts_with("packs/minimal-ink/")),
        "export files: {files:?}"
    );
    assert!(
        !files.iter().any(|file| file.contains("token") || file.contains("audit") || file.contains("events")),
        "secrets leaked into export manifest: {files:?}"
    );

    // Envelope on disk is encrypted: no plaintext markers or secrets.
    let envelope_text = fs::read_to_string(&output_path).unwrap();
    assert!(!envelope_text.contains("Focused build loop for tests"));
    assert!(!envelope_text.contains(secret_marker));
    assert!(!envelope_text.contains("SKILL.md"));
    let envelope_json: Value = serde_json::from_str(&envelope_text).unwrap();
    assert_eq!(envelope_json["algorithm"], "chacha20poly1305");
    assert!(envelope_json["ciphertext_hex"].as_str().unwrap_or("").len() > 64);

    // Decrypts with the right passphrase (library call), fails with a wrong one.
    let payload = read_encrypted_export(&output_path, passphrase).expect("decrypt export");
    {
        let skill = payload
            .files
            .iter()
            .find(|file| file.path == "skills/focus-build/SKILL.md")
            .expect("skill in decrypted payload");
        let bytes = uiflow_core::crypto::hex_decode(&skill.bytes_hex).expect("hex decode");
        let text = String::from_utf8(bytes).expect("utf8 skill");
        assert!(text.contains("Focused build loop for tests"));
    }
    assert!(read_encrypted_export(&output_path, "wrong-passphrase").is_err());

    // Custom output path is honored and leaves no default export behind.
    let custom = home.root.join("custom-export.json");
    let custom_arg = custom.to_string_lossy().into_owned();
    let (code, custom_out) = home.run_json_env(
        &["export", "--encrypted", "--output", &custom_arg],
        &pass_env,
    );
    assert_eq!(code, 0, "custom export output: {custom_out}");
    assert!(custom.is_file());
    let default_exports: Vec<_> = fs::read_dir(home.uiflow_home.join("exports"))
        .map(|entries| entries.flatten().collect())
        .unwrap_or_default();
    assert_eq!(
        default_exports.len(),
        1,
        "only the first (default-path) export should remain in exports/: {default_exports:?}"
    );
    assert_ne!(default_exports[0].path(), custom);
    home.cleanup();
}

#[test]
fn emit_queues_offline_when_no_daemon_and_validates_state() {
    let home = TestHome::new("emit");
    let (code, bad) = home.run_json(&["emit", "dance"]);
    assert_ne!(code, 0, "invalid avatar state should fail: {bad}");
    assert_eq!(bad["ok"], false);
    assert!(!home.uiflow_home.join("state").join("events.jsonl").exists());

    let (code, emitted) = home.run_json(&["emit", "thinking"]);
    assert_eq!(code, 0, "emit output: {emitted}");
    assert_eq!(emitted["delivered"], "queued");
    assert_eq!(emitted["state"], "thinking");
    let queue = home.uiflow_home.join("state").join("events.jsonl");
    let queued = fs::read_to_string(&queue).unwrap();
    let lines: Vec<&str> = queued.lines().collect();
    assert_eq!(lines.len(), 1);
    let event: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(event["kind"], "avatar.state");
    assert_eq!(event["payload"]["state"], "thinking");

    let (code, second) = home.run_json(&["emit", "working"]);
    assert_eq!(code, 0, "second emit output: {second}");
    assert_eq!(second["state"], "working");
    assert_eq!(fs::read_to_string(&queue).unwrap().lines().count(), 2);
    home.cleanup();
}

// Real PTY sessions use portable-pty's ConPTY backend on Windows, which can be
// unavailable in nested/headless agent sandboxes (see uiflow-control's
// `events_pty` tests, which are also Unix-only). Unix CI exercises this path.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrap_runs_command_and_propagates_exit_code() {
    let home = TestHome::new("wrap");
    let ok_cmd: Vec<&str> = vec![
        "wrap",
        "--",
        "sh",
        "-c",
        "printf '\\033]133;C\\007\\033]133;D;0\\007'; exit 0",
    ];
    let fail_cmd: Vec<&str> = vec!["wrap", "--", "sh", "-c", "exit 7"];

    let (code, ok) = home.run_json(&ok_cmd);
    assert_eq!(code, 0, "wrap success output: {ok}");
    assert_eq!(ok["exit_code"], 0);
    assert_eq!(ok["success"], true);
    assert!(ok["session_id"].as_str().unwrap_or("").len() >= 4);
    assert!(ok["event_count"].as_u64().unwrap_or(0) >= 1);

    let (code, failed) = home.run_json(&fail_cmd);
    assert_eq!(code, 7, "wrap should propagate the child exit code: {failed}");
    assert_eq!(failed["exit_code"], 7);
    assert_eq!(failed["success"], false);
    home.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn daemon_start_status_ipc_and_stop() {
    let home = TestHome::new("daemon-cli");
    home.write_ghostty();
    let endpoint = home.daemon_endpoint();
    // Status before start: not running, state file absent.
    let (code, before) = home.run_json(&["daemon", "status"]);
    assert_eq!(code, 0, "status output: {before}");
    assert_eq!(before["running"], false);
    assert_eq!(before["reachable"], false);

    // Start via CLI (spawns the sibling uiflowd headless binary).
    let (code, started) = home.run_json(&[
        "daemon",
        "start",
        "--headless",
        "--control-addr",
        "127.0.0.1:0",
    ]);
    assert_eq!(code, 0, "daemon start output: {started}");
    assert_eq!(started["started"], true);
    let pid = started["pid"].as_u64().expect("daemon pid");
    assert!(pid > 0);
    assert_eq!(started["endpoint"], endpoint.as_str());
    let log_path = PathBuf::from(started["log"].as_str().expect("daemon log path"));
    assert!(log_path.is_file(), "daemon log missing: {log_path:?}");
    assert_eq!(started["status"]["headless"], true);
    assert_eq!(started["status"]["running"], true);
    let _guard = CliDaemonGuard { home: &home };
    // IPC ping works directly against the default endpoint.
    let ping = wait_ready(&endpoint).await;
    assert_eq!(ping["pong"], true);
    assert_eq!(ping["headless"], true);
    assert_eq!(ping["pid"], pid);

    // Status via CLI uses IPC and reflects daemon state.
    let (code, status) = home.run_json(&["daemon", "status"]);
    assert_eq!(code, 0, "daemon status output: {status}");
    assert_eq!(status["running"], true);
    assert_eq!(status["pid"], pid);
    assert_eq!(status["headless"], true);
    assert_eq!(status["pack_id"], Value::Null);
    assert_eq!(status["policy"]["state"], "unconfigured");
    assert!(status["packs"].as_array().map(Vec::len).unwrap_or(0) >= 5);
    assert_eq!(
        status["fs"]["enabled"], true,
        "watcher should be enabled by default"
    );
    let control_api = status["control_api"].as_str().unwrap_or("").to_string();
    assert!(control_api.starts_with("http://127.0.0.1:"), "control api: {control_api}");

    // Emit now goes through daemon IPC instead of the offline queue.
    let (code, emitted) = home.run_json(&["emit", "waiting_approval"]);
    assert_eq!(code, 0, "emit via daemon: {emitted}");
    assert_eq!(emitted["delivered"], "ipc");
    assert_eq!(emitted["state"], "waiting_approval");
    assert!(!home.uiflow_home.join("state").join("events.jsonl").exists());
    let (_, status) = home.run_json(&["daemon", "status"]);
    assert_eq!(status["avatar_state"], "waiting_approval");

    // Stop via CLI.
    let (code, stopped) = home.run_json(&["daemon", "stop"]);
    assert_eq!(code, 0, "daemon stop output: {stopped}");
    assert_eq!(stopped["stopped"], true);
    assert_eq!(stopped["running"], false);

    // Endpoint stops answering and daemon state file is removed.
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match ipc_call(&endpoint, "daemon.ping", json!({}), Duration::from_millis(300)).await {
            Err(IpcError::Unavailable(_)) => break,
            _ if Instant::now() >= deadline => panic!("daemon IPC still answering after stop"),
            _ => tokio::time::sleep(Duration::from_millis(80)).await,
        }
    }
    let (code, after) = home.run_json(&["daemon", "status"]);
    assert_eq!(code, 0, "status after stop: {after}");
    assert_eq!(after["running"], false);
    assert_eq!(after["state"], Value::Null);
    assert!(!home.uiflow_home.join("state").join("daemon.json").exists());

    // Stopping again is a benign no-op.
    let (code, again) = home.run_json(&["daemon", "stop"]);
    assert_eq!(code, 0, "second stop output: {again}");
    assert_eq!(again["stopped"], false);

    // The daemon wrote structured log lines to the log file.
    let log_text = fs::read_to_string(&log_path).unwrap_or_default();
    assert!(!log_text.trim().is_empty(), "daemon log is empty");
    drop(_guard);
    home.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn daemon_rpc_apply_mode_overlay_tray_events_and_watcher() {
    let home = TestHome::new("daemon-rpc");
    let ghostty_before = home.write_ghostty();
    let endpoint = home.daemon_endpoint();
    let daemon = home.spawn_daemon(&[]);
    let ping = wait_ready(&endpoint).await;
    assert_eq!(ping["pong"], true);

    // Initial status: no active pack, unconfigured policy, no transactions.
    let status = ipc_call(&endpoint, "daemon.status", json!({}), Duration::from_secs(3))
        .await
        .expect("daemon.status");
    assert_eq!(status["running"], true);
    assert_eq!(status["headless"], true);
    assert_eq!(status["pack_id"], Value::Null);
    assert_eq!(status["can_undo"], false);
    assert_eq!(status["policy"]["state"], "unconfigured");
    assert!(status["fs"]["tracked"].as_u64().unwrap_or(0) >= 1);

    // packs.list exposes bundled packs.
    let packs = ipc_call(&endpoint, "packs.list", json!({}), Duration::from_secs(3))
        .await
        .expect("packs.list");
    let pack_ids: Vec<&str> = packs["packs"]
        .as_array()
        .expect("packs array")
        .iter()
        .filter_map(|pack| pack["id"].as_str())
        .collect();
    assert!(pack_ids.contains(&"minimal-ink"), "packs: {pack_ids:?}");
    assert!(pack_ids.contains(&"anime-sakura"), "packs: {pack_ids:?}");
    assert_eq!(packs["active_pack"], Value::Null);

    // pack.diff is read-only and policy aware.
    let diff = ipc_call(
        &endpoint,
        "pack.diff",
        json!({ "pack": "anime-sakura" }),
        Duration::from_secs(3),
    )
    .await
    .expect("pack.diff");
    assert_eq!(diff["pack"]["id"], "anime-sakura");
    let ghostty_diff = diff["targets"]
        .as_array()
        .expect("diff targets")
        .iter()
        .find(|target| target["adapter_id"] == "terminal.ghostty")
        .expect("ghostty target in diff");
    assert_eq!(ghostty_diff["status"], "would_apply");
    assert_eq!(fs::read_to_string(home.ghostty_config_path()).unwrap(), ghostty_before);

    // pack.apply applies through the daemon and writes the terminal config.
    let report = ipc_call(
        &endpoint,
        "pack.apply",
        json!({ "pack": "anime-sakura" }),
        Duration::from_secs(10),
    )
    .await
    .expect("pack.apply");
    assert_eq!(report["changed"], true);
    assert_eq!(report["pack_id"], "anime-sakura");
    let tx_id = report["tx_id"].as_str().expect("tx id").to_string();
    assert!(fs::read_to_string(home.ghostty_config_path())
        .unwrap()
        .contains("formadeck"));
    let status = ipc_call(&endpoint, "daemon.status", json!({}), Duration::from_secs(3))
        .await
        .expect("daemon.status");
    assert_eq!(status["pack_id"], "anime-sakura");
    assert_eq!(status["can_undo"], true);
    assert_eq!(status["active_pack"]["pack_id"], "anime-sakura");
    assert_eq!(status["active_pack"]["workflow_id"], "anime-sakura");
    assert_eq!(status["transaction_count"], 1);

    // mode.list / mode.switch through the daemon.
    let modes = ipc_call(&endpoint, "mode.list", json!({}), Duration::from_secs(3))
        .await
        .expect("mode.list");
    assert_eq!(modes["modes"].as_array().map(Vec::len), Some(3));
    let switched = ipc_call(
        &endpoint,
        "mode.switch",
        json!({ "mode": "review" }),
        Duration::from_secs(5),
    )
    .await
    .expect("mode.switch");
    assert_eq!(switched["mode_id"], "review");
    assert_eq!(switched["workflow_id"], "anime-sakura");
    let status = ipc_call(&endpoint, "daemon.status", json!({}), Duration::from_secs(3))
        .await
        .expect("daemon.status");
    assert_eq!(status["mode_id"], "review");
    let workspace: Value =
        serde_json::from_str(&fs::read_to_string(home.workspace_file()).unwrap()).unwrap();
    assert_eq!(workspace["mode_id"], "review");
    assert_eq!(workspace["pack_id"], "anime-sakura");

    // Unknown mode maps to a NOT_FOUND application error.
    let missing = ipc_call(
        &endpoint,
        "mode.switch",
        json!({ "mode": "nope" }),
        Duration::from_secs(3),
    )
    .await
    .expect_err("unknown mode must fail");
    match missing {
        IpcError::Remote(rpc) => assert_eq!(rpc.code, uiflow_app::ipc::NOT_FOUND, "rpc: {rpc:?}"),
        other => panic!("unexpected error: {other:?}"),
    }

    // overlay.status / overlay.set_state / daemon.pause.
    let overlay = ipc_call(&endpoint, "overlay.status", json!({}), Duration::from_secs(3))
        .await
        .expect("overlay.status");
    assert_eq!(overlay["paused"], false);
    let set_state = ipc_call(
        &endpoint,
        "overlay.set_state",
        json!({ "state": "thinking" }),
        Duration::from_secs(3),
    )
    .await
    .expect("overlay.set_state");
    assert_eq!(set_state["state"], "thinking");
    let overlay = ipc_call(&endpoint, "overlay.status", json!({}), Duration::from_secs(3))
        .await
        .expect("overlay.status");
    assert_eq!(overlay["state"], "thinking");
    let paused = ipc_call(
        &endpoint,
        "daemon.pause",
        json!({ "paused": true }),
        Duration::from_secs(3),
    )
    .await
    .expect("daemon.pause");
    assert_eq!(paused["paused"], true);
    let overlay = ipc_call(&endpoint, "overlay.status", json!({}), Duration::from_secs(3))
        .await
        .expect("overlay.status");
    assert_eq!(overlay["paused"], true);

    // tray.menu exposes the exact contract labels plus state flags.
    let menu = ipc_call(&endpoint, "tray.menu", json!({}), Duration::from_secs(3))
        .await
        .expect("tray.menu");
    let labels: Vec<&str> = menu["items"]
        .as_array()
        .expect("menu items")
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert_eq!(
        labels,
        vec![
            "Pause Overlay",
            "Switch Mode",
            "Open Studio",
            "Undo Last",
            "Quit"
        ]
    );
    assert_eq!(menu["paused"], true);
    assert_eq!(menu["can_undo"], true);
    assert_eq!(menu["mode_id"], "review");
    assert_eq!(menu["mode_label"], "Blossom Review");

    // tray.invoke: pause toggles overlay suspension.
    let invoked = ipc_call(
        &endpoint,
        "tray.invoke",
        json!({ "action": "pause_overlay" }),
        Duration::from_secs(3),
    )
    .await
    .expect("tray.invoke pause");
    assert_eq!(invoked["action"], "pause_overlay");
    assert_eq!(invoked["performed"], true);
    assert_eq!(invoked["detail"]["paused"], false);
    let overlay = ipc_call(&endpoint, "overlay.status", json!({}), Duration::from_secs(3))
        .await
        .expect("overlay.status");
    assert_eq!(overlay["paused"], false);

    // tray.invoke: Switch Mode cycles to the next workflow mode.
    let invoked = ipc_call(
        &endpoint,
        "tray.invoke",
        json!({ "action": "switch_mode" }),
        Duration::from_secs(5),
    )
    .await
    .expect("tray.invoke switch_mode");
    assert_eq!(invoked["performed"], true);
    let status = ipc_call(&endpoint, "daemon.status", json!({}), Duration::from_secs(3))
        .await
        .expect("daemon.status");
    assert_eq!(status["mode_id"], "rest");

    // tray.invoke: Open Studio is unconfigured in tests -> performed=false.
    let invoked = ipc_call(
        &endpoint,
        "tray.invoke",
        json!({ "action": "open_studio" }),
        Duration::from_secs(3),
    )
    .await
    .expect("tray.invoke open_studio");
    assert_eq!(invoked["action"], "open_studio");
    assert_eq!(invoked["performed"], false);
    assert!(invoked["message"]
        .as_str()
        .unwrap_or("")
        .contains("UIFLOW_STUDIO"));

    // event.emit handles an event synchronously and dispatches through the workflow.
    let emitted = ipc_call(
        &endpoint,
        "event.emit",
        json!({ "state": "working" }),
        Duration::from_secs(5),
    )
    .await
    .expect("event.emit");
    assert_eq!(emitted["handled"], true);
    assert_eq!(emitted["kind"], "avatar.state");
    assert_eq!(emitted["avatar_state"], "working");
    assert_eq!(emitted["workflow"]["workflow_id"], "anime-sakura");
    let status = ipc_call(&endpoint, "daemon.status", json!({}), Duration::from_secs(3))
        .await
        .expect("daemon.status");
    assert_eq!(status["avatar_state"], "working");
    assert!(status["events_handled"].as_u64().unwrap_or(0) >= 1);

    // Event kinds pass through the workflow runner: anime-sakura's
    // `on-prompt-submitted` rule sets the avatar to working.
    let emitted = ipc_call(
        &endpoint,
        "event.emit",
        json!({ "kind": "agent.prompt.submitted", "source": "e2e-test", "payload": { "text": "hi" } }),
        Duration::from_secs(5),
    )
    .await
    .expect("event.emit kind");
    assert_eq!(emitted["handled"], true);
    assert_eq!(emitted["kind"], "agent.prompt.submitted");
    assert_eq!(emitted["avatar_state"], "working");
    let matched: Vec<&str> = emitted["workflow"]["matched_rules"]
        .as_array()
        .expect("matched_rules")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(matched.contains(&"on-prompt-submitted"), "matched: {matched:?}");
    let status = ipc_call(&endpoint, "daemon.status", json!({}), Duration::from_secs(3))
        .await
        .expect("daemon.status");
    assert_eq!(status["avatar_state"], "working");
    assert!(status["events_handled"].as_u64().unwrap_or(0) >= 2);

    let audit = ipc_call(&endpoint, "audit.verify", json!({}), Duration::from_secs(3))
        .await
        .expect("audit.verify");
    assert_eq!(audit["ok"], true);
    assert!(audit["entries"].as_u64().unwrap_or(0) >= 2);

    // policy.status over unconfigured default.
    let policy = ipc_call(&endpoint, "policy.status", json!({}), Duration::from_secs(3))
        .await
        .expect("policy.status");
    assert_eq!(policy["state"], "unconfigured");
    assert_eq!(policy["configured"], false);

    // Self-write suppression: the daemon's own apply must be absorbed by the
    // watcher (no fs.changed events for active-pack.json / workspace.json).
    let mut suppressed_ok = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let fs_status = ipc_call(&endpoint, "fs.status", json!({}), Duration::from_secs(3))
            .await
            .expect("fs.status");
        if fs_status["suppressed"].as_u64().unwrap_or(0) >= 1 {
            suppressed_ok = true;
            assert_eq!(
                fs_status["events"].as_u64().unwrap_or(0),
                0,
                "self writes must not surface as external fs events: {fs_status}"
            );
            break;
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    assert!(suppressed_ok, "watcher did not absorb the daemon's own state writes");

    // daemon.undo through IPC rolls back the pack transaction. This must run
    // before any external edit to a WAL-tracked file: the patcher refuses to
    // roll back files modified after the transaction.
    let undo = ipc_call(
        &endpoint,
        "daemon.undo",
        json!({ "tx_id": tx_id }),
        Duration::from_secs(8),
    )
    .await
    .expect("daemon.undo");
    assert_eq!(undo["tx_id"], tx_id.as_str());
    assert_eq!(undo["already_rolled_back"], false);
    assert_eq!(fs::read_to_string(home.ghostty_config_path()).unwrap(), ghostty_before);
    assert!(!home.active_pack_file().exists());

    // An external edit to a tracked state file surfaces as an fs.changed event.
    let workspace_path = home.workspace_file();
    let external_workspace = json!({
        "schema_version": uiflow_app::state::WORKSPACE_STATE_SCHEMA,
        "pack_id": null,
        "mode_id": null,
        "theme_id": null,
        "avatar_state": "idle",
        "updated_at_rfc3339": "2026-01-01T00:00:00Z",
    });
    fs::write(
        &workspace_path,
        serde_json::to_string_pretty(&external_workspace).unwrap(),
    )
    .unwrap();
    let mut external_seen = false;
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        let fs_status = ipc_call(&endpoint, "fs.status", json!({}), Duration::from_secs(3))
            .await
            .expect("fs.status");
        if fs_status["events"].as_u64().unwrap_or(0) >= 1 {
            external_seen = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    assert!(external_seen, "external workspace.json write was not observed");

    // daemon.reload refreshes from disk after the external edit without error.
    let reloaded = ipc_call(&endpoint, "daemon.reload", json!({}), Duration::from_secs(5))
        .await
        .expect("daemon.reload");
    assert_eq!(reloaded["reloaded"], true);

    // tray.invoke Quit shuts the daemon down.
    let invoked = ipc_call(
        &endpoint,
        "tray.invoke",
        json!({ "action": "quit" }),
        Duration::from_secs(3),
    )
    .await
    .expect("tray.invoke quit");
    assert_eq!(invoked["performed"], true);
    drop(daemon);
    home.cleanup();
}

/// Ask a directly spawned test daemon to shut down and wait until its IPC
/// endpoint stops answering (so the next phase can reuse the same pipe/socket).
async fn shutdown_daemon(endpoint: &str, daemon: DaemonGuard) {
    let _ = ipc_call(
        endpoint,
        "daemon.shutdown",
        json!({}),
        Duration::from_secs(3),
    )
    .await;
    drop(daemon);
    let deadline = Instant::now() + Duration::from_secs(6);
    while ipc_call(endpoint, "daemon.ping", json!({}), Duration::from_millis(200))
        .await
        .is_ok()
    {
        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn daemon_enforces_signed_policy_and_fails_closed_over_ipc() {
    let home = TestHome::new("daemon-policy");
    let ghostty_before = home.write_ghostty();
    let endpoint = home.daemon_endpoint();

    // Phase 1: signed policy that only allows editor targets. The detected
    // terminal target is denied before any write (POLICY_DENIED) and the
    // denial is recorded in the audit ledger.
    let (mut editor_only, sk) = sample_signed_org_policy();
    editor_only.policy_id = "acme-editor-only-2026".into();
    editor_only.autonomy_ceiling.allowed_targets = vec!["editor".into()];
    editor_only
        .sign_with_key("acme-root-2026", &sk)
        .expect("re-sign policy");
    let deny_path = home.write_policy("daemon-deny.json", &editor_only);
    let deny_arg = deny_path.to_string_lossy().into_owned();
    let daemon = home.spawn_daemon(&["--policy", &deny_arg]);
    wait_ready(&endpoint).await;

    let policy = ipc_call(&endpoint, "policy.status", json!({}), Duration::from_secs(3))
        .await
        .expect("policy.status");
    assert_eq!(policy["state"], "active");
    assert_eq!(policy["policy_id"], "acme-editor-only-2026");
    assert_eq!(policy["audit_required"], true);

    let apply_err = ipc_call(
        &endpoint,
        "pack.apply",
        json!({ "pack": "minimal-ink" }),
        Duration::from_secs(5),
    )
    .await
    .expect_err("terminal apply must be denied by policy");
    match apply_err {
        IpcError::Remote(rpc) => {
            assert_eq!(rpc.code, POLICY_DENIED, "rpc: {rpc:?}");
            assert!(rpc.message.to_lowercase().contains("policy"));
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(
        fs::read_to_string(home.ghostty_config_path()).unwrap(),
        ghostty_before
    );
    assert!(!home.active_pack_file().exists());

    let audit = ipc_call(&endpoint, "audit.verify", json!({}), Duration::from_secs(3))
        .await
        .expect("audit.verify");
    assert_eq!(audit["ok"], true);
    assert!(
        audit["entries"].as_u64().unwrap_or(0) >= 1,
        "preflight denials must be audited: {audit}"
    );
    shutdown_daemon(&endpoint, daemon).await;

    // Phase 2: tampered policy -> fail closed. The daemon still answers
    // ping/status, reports `load_failed`, and denies governed actions.
    let (allowed, _sk2) = sample_signed_org_policy();
    let mut tampered = allowed.clone();
    tampered.policy_id = "acme-tampered-2026".into();
    let tampered_path = home.write_policy("daemon-tampered.json", &tampered);
    let tampered_arg = tampered_path.to_string_lossy().into_owned();
    let daemon = home.spawn_daemon(&["--policy", &tampered_arg]);
    let ping = wait_ready(&endpoint).await;
    assert_eq!(ping["pong"], true);

    let policy = ipc_call(&endpoint, "policy.status", json!({}), Duration::from_secs(3))
        .await
        .expect("policy.status");
    assert_eq!(policy["state"], "load_failed");
    assert_eq!(policy["configured"], true);
    assert!(policy["policy_id"].is_null());

    let apply_err = ipc_call(
        &endpoint,
        "pack.apply",
        json!({ "pack": "minimal-ink" }),
        Duration::from_secs(5),
    )
    .await
    .expect_err("tampered policy must fail closed");
    match apply_err {
        IpcError::Remote(rpc) => assert_eq!(rpc.code, POLICY_DENIED, "rpc: {rpc:?}"),
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(
        fs::read_to_string(home.ghostty_config_path()).unwrap(),
        ghostty_before
    );
    assert!(!home.active_pack_file().exists());
    shutdown_daemon(&endpoint, daemon).await;

    // Phase 3: valid HOOTL policy (allows terminal/editor/agent targets) ->
    // apply succeeds under the policy; an L2 mode switch targets
    // `workflow:<id>`, which is not in allowed_targets, so it is denied while
    // the active pack stays in place.
    let allowed_path = home.write_policy("daemon-allowed.json", &allowed);
    let allowed_arg = allowed_path.to_string_lossy().into_owned();
    let daemon = home.spawn_daemon(&["--policy", &allowed_arg]);
    wait_ready(&endpoint).await;

    let report = ipc_call(
        &endpoint,
        "pack.apply",
        json!({ "pack": "minimal-ink" }),
        Duration::from_secs(8),
    )
    .await
    .expect("policy-allowed apply");
    assert_eq!(report["changed"], true);
    assert_eq!(report["policy"]["state"], "active");
    assert_eq!(report["policy"]["policy_id"], "acme-hootl-2026");
    assert_eq!(report["audit_required"], true);
    assert!(fs::read_to_string(home.ghostty_config_path())
        .unwrap()
        .contains("formadeck"));

    let mode_err = ipc_call(
        &endpoint,
        "mode.switch",
        json!({ "mode": "writing" }),
        Duration::from_secs(3),
    )
    .await
    .expect_err("mode switch must be denied by policy");
    match mode_err {
        IpcError::Remote(rpc) => {
            assert_eq!(rpc.code, POLICY_DENIED, "rpc: {rpc:?}");
            assert!(
                rpc.message.to_lowercase().contains("policy")
                    || rpc.message.contains("allowed_targets"),
                "unexpected denial message: {}",
                rpc.message
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }
    let workspace: Value =
        serde_json::from_str(&fs::read_to_string(home.workspace_file()).unwrap()).unwrap();
    assert!(workspace["mode_id"].is_null(), "denied switch must not change mode");

    let audit = ipc_call(&endpoint, "audit.verify", json!({}), Duration::from_secs(3))
        .await
        .expect("audit.verify");
    assert_eq!(audit["ok"], true);
    assert!(audit["entries"].as_u64().unwrap_or(0) >= 2, "audit: {audit}");

    let undo = ipc_call(&endpoint, "daemon.undo", json!({}), Duration::from_secs(8))
        .await
        .expect("daemon.undo");
    assert_eq!(undo["already_rolled_back"], false);
    assert_eq!(
        fs::read_to_string(home.ghostty_config_path()).unwrap(),
        ghostty_before
    );
    assert!(!home.active_pack_file().exists());

    shutdown_daemon(&endpoint, daemon).await;
    home.cleanup();
}
