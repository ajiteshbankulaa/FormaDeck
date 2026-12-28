// SPDX-License-Identifier: MPL-2.0
//! Project-level Agent Governance: unified instruction file discovery/sync
//! (`AGENTS.md`, `CLAUDE.md`, `.cursorrules`, `.mcp.json`, etc.) and per-repo
//! Policy Profiles (`review-only`, `safe-edit`, `autonomous`).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bridge::user_home_dir;

const RULE_FILES: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    ".cursorrules",
    ".github/copilot-instructions.md",
    ".mcp.json",
    ".codex/config.toml",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleFileStatus {
    pub name: String,
    pub path: String,
    pub exists: bool,
    pub bytes: u64,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPolicy {
    pub profile: String,
    pub max_runtime_secs: u64,
    pub spend_cap_usd: f64,
    pub allow_shell: bool,
}

impl Default for ProjectPolicy {
    fn default() -> Self {
        Self {
            profile: "safe-edit".to_string(),
            max_runtime_secs: 600,
            spend_cap_usd: 5.0,
            allow_shell: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGovernanceSnapshot {
    pub repo_root: String,
    pub rules: Vec<RuleFileStatus>,
    pub mcp_servers: Vec<String>,
    pub policy: ProjectPolicy,
}

fn policy_store_path() -> Option<PathBuf> {
    user_home_dir().map(|h| h.join(".uiflow").join("project_policies.json"))
}

fn norm_key(path: &str) -> String {
    path.trim().replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn load_policies() -> HashMap<String, ProjectPolicy> {
    policy_store_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<HashMap<String, ProjectPolicy>>(&raw).ok())
        .unwrap_or_default()
}

fn save_policies(map: &HashMap<String, ProjectPolicy>) -> Result<(), String> {
    let path = policy_store_path().ok_or_else(|| "Home directory unavailable.".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let raw = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
    fs::write(path, raw).map_err(|e| e.to_string())
}

fn read_preview(path: &Path) -> String {
    let Ok(raw) = fs::read_to_string(path) else {
        return String::new();
    };
    let line = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if line.chars().count() <= 100 {
        line.to_string()
    } else {
        let mut out: String = line.chars().take(99).collect();
        out.push('…');
        out
    }
}

fn parse_mcp_servers(repo: &Path) -> Vec<String> {
    let mcp_path = repo.join(".mcp.json");
    let Ok(raw) = fs::read_to_string(mcp_path) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let mut keys: Vec<String> = val
        .get("mcpServers")
        .and_then(Value::as_object)
        .map(|obj| obj.keys().cloned().collect())
        .unwrap_or_default();
    keys.sort();
    keys
}

pub fn scan_project_governance(repo_root: &str) -> Result<ProjectGovernanceSnapshot, String> {
    let root = PathBuf::from(repo_root.trim());
    if !root.is_dir() {
        return Err("Project folder not found.".to_string());
    }
    let rules = RULE_FILES
        .iter()
        .map(|name| {
            let full = root.join(name);
            let meta = fs::metadata(&full).ok();
            RuleFileStatus {
                name: (*name).to_string(),
                path: full.display().to_string(),
                exists: meta.as_ref().map(|m| m.is_file()).unwrap_or(false),
                bytes: meta.map(|m| m.len()).unwrap_or(0),
                preview: read_preview(&full),
            }
        })
        .collect();
    let policies = load_policies();
    let policy = policies.get(&norm_key(repo_root)).cloned().unwrap_or_default();
    Ok(ProjectGovernanceSnapshot {
        repo_root: repo_root.trim().to_string(),
        rules,
        mcp_servers: parse_mcp_servers(&root),
        policy,
    })
}

pub fn sync_project_rules(
    repo_root: &str,
    source_name: &str,
    target_names: Vec<String>,
) -> Result<usize, String> {
    let allowed = ["AGENTS.md", "CLAUDE.md", ".cursorrules", ".github/copilot-instructions.md"];
    if !allowed.contains(&source_name) {
        return Err(format!("Unsupported source rule file '{source_name}'."));
    }
    let root = PathBuf::from(repo_root.trim());
    if !root.is_dir() {
        return Err("Project folder not found.".to_string());
    }
    let source_path = root.join(source_name);
    let content = fs::read_to_string(&source_path)
        .map_err(|_| format!("Source file '{source_name}' does not exist."))?;
    let synced_body = format!(
        "<!-- Synced from {source_name} by FormaDeck -->\n\n{}",
        content.trim_start()
    );
    let mut written = 0usize;
    for target in target_names {
        if target == source_name || !allowed.contains(&target.as_str()) {
            continue;
        }
        let target_path = root.join(&target);
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&target_path, &synced_body).map_err(|e| e.to_string())?;
        written += 1;
    }
    Ok(written)
}

pub fn get_policy_for_repo(repo_root: &str) -> ProjectPolicy {
    if repo_root.trim().is_empty() {
        return ProjectPolicy::default();
    }
    load_policies()
        .get(&norm_key(repo_root))
        .cloned()
        .unwrap_or_default()
}

pub fn save_project_policy(repo_root: &str, policy: ProjectPolicy) -> Result<ProjectPolicy, String> {
    let profile = match policy.profile.as_str() {
        "review-only" | "safe-edit" | "autonomous" => policy.profile.clone(),
        other => return Err(format!("Unsupported policy profile '{other}'.")),
    };
    let normalized = ProjectPolicy {
        profile,
        max_runtime_secs: policy.max_runtime_secs.clamp(30, 14_400),
        spend_cap_usd: policy.spend_cap_usd.clamp(0.0, 500.0),
        allow_shell: policy.allow_shell,
    };
    let mut policies = load_policies();
    policies.insert(norm_key(repo_root), normalized.clone());
    save_policies(&policies)?;
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn scans_and_syncs_project_rules_and_policies() {
        let dir = std::env::temp_dir().join(format!(
            "fd-gov-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("AGENTS.md"), "# Repo Rules\nRun tests before push.\n").unwrap();
        fs::write(
            dir.join(".mcp.json"),
            r#"{"mcpServers":{"formadeck":{"url":"http://127.0.0.1:17779/mcp"}}}"#,
        )
        .unwrap();

        let snap = scan_project_governance(dir.to_str().unwrap()).unwrap();
        assert_eq!(snap.mcp_servers, vec!["formadeck"]);
        assert!(snap.rules.iter().any(|r| r.name == "AGENTS.md" && r.exists));
        assert!(snap.rules.iter().any(|r| r.name == "CLAUDE.md" && !r.exists));

        let count = sync_project_rules(
            dir.to_str().unwrap(),
            "AGENTS.md",
            vec!["CLAUDE.md".into(), ".cursorrules".into()],
        )
        .unwrap();
        assert_eq!(count, 2);
        assert!(fs::read_to_string(dir.join("CLAUDE.md")).unwrap().contains("Run tests before push."));
        assert!(fs::read_to_string(dir.join(".cursorrules")).unwrap().contains("Synced from AGENTS.md"));

        assert!(sync_project_rules(dir.to_str().unwrap(), "../evil.md", vec!["CLAUDE.md".into()]).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
