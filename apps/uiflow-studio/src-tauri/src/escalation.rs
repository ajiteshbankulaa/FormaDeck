// SPDX-License-Identifier: MPL-2.0
//! Remote Escalation Bridge: forwards high-priority approvals, questions, and
//! failures to Slack, Discord, or a custom HTTPS webhook so developers can monitor
//! long autonomous runs from their phone.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::bridge::{silent_command, user_home_dir};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EscalationConfig {
    pub enabled: bool,
    pub provider: String,
    pub webhook_url: String,
    pub notify_approvals: bool,
    pub notify_questions: bool,
    pub notify_failures: bool,
}

impl Default for EscalationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "slack".to_string(),
            webhook_url: String::new(),
            notify_approvals: true,
            notify_questions: true,
            notify_failures: true,
        }
    }
}

fn config_path() -> Option<PathBuf> {
    user_home_dir().map(|h| h.join(".uiflow").join("escalation_config.json"))
}

pub fn load_config() -> EscalationConfig {
    config_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<EscalationConfig>(&raw).ok())
        .unwrap_or_default()
}

pub fn validate_webhook_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Ok(String::new());
    }
    if !url.starts_with("https://") {
        return Err("Webhook URL must start with https://".to_string());
    }
    let after_scheme = &url["https://".len()..];
    let host_port = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .trim_matches(['[', ']']);
    if host.is_empty()
        || host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
    {
        return Err("Webhook URL must target a public HTTPS host.".to_string());
    }
    Ok(url.to_string())
}

pub fn save_config(mut cfg: EscalationConfig) -> Result<EscalationConfig, String> {
    cfg.webhook_url = validate_webhook_url(&cfg.webhook_url)?;
    cfg.provider = match cfg.provider.as_str() {
        "slack" | "discord" | "webhook" => cfg.provider,
        _ => "webhook".to_string(),
    };
    let path = config_path().ok_or_else(|| "Home directory unavailable.".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let raw = serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
    fs::write(path, raw).map_err(|e| e.to_string())?;
    Ok(cfg)
}

pub fn send_remote_escalation(
    kind: &str,
    title: &str,
    body: &str,
    project: &str,
) -> Result<String, String> {
    let cfg = load_config();
    if cfg.webhook_url.is_empty() {
        return Err("Configure an HTTPS webhook URL first.".to_string());
    }
    let url = validate_webhook_url(&cfg.webhook_url)?;
    let prefix = match kind {
        "approval" => "◆ APPROVAL",
        "failure" => "▲ FAILED",
        "question" => "? QUESTION",
        _ => "● FORMADECK",
    };
    let formatted = if project.trim().is_empty() {
        format!("{prefix} — {title}\n{body}")
    } else {
        format!("{prefix} [{project}] — {title}\n{body}")
    };
    let payload = json!({
        "text": formatted,
        "content": formatted,
        "source": "FormaDeck",
        "kind": kind,
        "project": project,
    })
    .to_string();

    #[cfg(windows)]
    {
        let script = r#"
$ErrorActionPreference = 'Stop'
$url = $env:FD_WEBHOOK_URL
$body = $env:FD_WEBHOOK_BODY
Invoke-RestMethod -Uri $url -Method Post -ContentType 'application/json' -Body $body | Out-Null
Write-Output 'ok'
"#;
        let out = silent_command("powershell")
            .args(["-NoProfile", "-Command", script])
            .env("FD_WEBHOOK_URL", &url)
            .env("FD_WEBHOOK_BODY", &payload)
            .output()
            .map_err(|e| format!("Failed to invoke webhook: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if err.is_empty() {
                "Webhook delivery failed.".to_string()
            } else {
                err
            });
        }
        Ok("Delivered".to_string())
    }
    #[cfg(not(windows))]
    {
        let out = silent_command("curl")
            .args(["-fsS", "-X", "POST", "-H", "Content-Type: application/json", "-d", &payload, &url])
            .output()
            .map_err(|e| format!("Failed to invoke curl: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok("Delivered".to_string())
    }
}

pub fn should_dispatch(cfg: &EscalationConfig, kind: &str) -> bool {
    if !cfg.enabled || cfg.webhook_url.trim().is_empty() {
        return false;
    }
    match kind {
        "approval" => cfg.notify_approvals,
        "question" => cfg.notify_questions,
        "failure" => cfg.notify_failures,
        _ => true,
    }
}

pub fn dispatch_if_enabled(kind: &str, title: &str, body: &str, project: &str) {
    let cfg = load_config();
    if !should_dispatch(&cfg, kind) || !crate::licensing::has_feature("remote_escalation") {
        return;
    }
    let kind = kind.to_string();
    let title = title.to_string();
    let body = body.to_string();
    let project = project.to_string();
    std::thread::spawn(move || {
        let _ = send_remote_escalation(&kind, &title, &body, &project);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gates_automatic_dispatch_by_enabled_and_event_kind() {
        let mut cfg = EscalationConfig::default();
        cfg.webhook_url = "https://hooks.slack.com/services/T0/B0/XX".into();
        assert!(!should_dispatch(&cfg, "question"));
        cfg.enabled = true;
        cfg.notify_questions = false;
        assert!(!should_dispatch(&cfg, "question"));
        assert!(should_dispatch(&cfg, "approval"));
        assert!(should_dispatch(&cfg, "failure"));
    }

    #[test]
    fn validates_https_webhook_urls_and_rejects_unsafe_targets() {
        assert!(validate_webhook_url("https://hooks.slack.com/services/T0/B0/XX").is_ok());
        assert!(validate_webhook_url("https://discord.com/api/webhooks/123/abc").is_ok());
        assert!(validate_webhook_url("").is_ok());
        assert!(validate_webhook_url("http://hooks.slack.com/services/T0").is_err());
        assert!(validate_webhook_url("https://localhost/hook").is_err());
        assert!(validate_webhook_url("https://127.0.0.1:8080/hook").is_err());
        assert!(validate_webhook_url("https://192.168.1.5/hook").is_err());
    }
}
