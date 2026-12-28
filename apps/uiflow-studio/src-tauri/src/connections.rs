// SPDX-License-Identifier: MPL-2.0
//! Inventory is observational. Never execute a user-supplied launcher or inspect window contents.
use crate::bridge::{find_binary_on_path, silent_command, user_home_dir};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    installed: Vec<String>,
    running: Vec<String>,
    extensions: Vec<String>,
}

fn name(raw: &str) -> String {
    let lower = raw
        .trim()
        .trim_matches('"')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

fn running(commands: &str, watches: &[String]) -> Vec<String> {
    let known: &[(&str, &[&str])] = &[
        (
            "Freebuff",
            &[
                "freebuff",
                "freebuff-desktop",
                "codebuff",
                "codebuff-desktop",
            ],
        ),
        (
            "VS Code",
            &["code", "visual studio code", "code - insiders"],
        ),
        ("Cursor", &["cursor", "cursor-agent"]),
        ("GitHub Desktop", &["githubdesktop", "github desktop"]),
        ("GitHub Copilot", &["copilot", "github copilot"]),
        ("Claude", &["claude", "claude code"]),
        ("Codex", &["codex", "openai.codex"]),
        ("Gemini CLI", &["gemini"]),
        ("OpenCode", &["opencode"]),
        ("Antigravity", &["antigravity"]),
        ("Windsurf", &["windsurf"]),
        ("Zed", &["zed"]),
        ("Neovim", &["nvim"]),
        ("Windows Terminal", &["windowsterminal", "wt"]),
        (
            "Docker",
            &["docker desktop", "dockerd", "com.docker.backend"],
        ),
        ("lazygit", &["lazygit"]),
    ];
    let names: BTreeSet<_> = commands
        .lines()
        .map(|line| {
            name(if line.starts_with('"') {
                line.split("\",").next().unwrap_or("")
            } else {
                line
            })
        })
        .collect();
    let mut result = BTreeSet::new();
    for (label, aliases) in known {
        if aliases.iter().any(|alias| names.contains(*alias)) {
            result.insert(label.to_string());
        }
    }
    for watch in watches.iter().take(32) {
        if !watch.is_empty() && names.contains(&name(watch)) {
            result.insert(watch.clone());
        }
    }
    result.into_iter().collect()
}

pub fn processes(watches: &[String]) -> Vec<String> {
    #[cfg(windows)]
    let out = silent_command("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .output();
    #[cfg(not(windows))]
    let out = silent_command("ps").args(["-e", "-o", "comm="]).output();
    out.ok()
        .map(|o| running(&String::from_utf8_lossy(&o.stdout), watches))
        .unwrap_or_default()
}

#[tauri::command]
pub async fn scan_tools(watches: Vec<String>) -> Result<Inventory, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let tools = [
            ("Freebuff", "freebuff"),
            ("Antigravity CLI", "agy"),
            ("Aider", "aider"),
            ("Goose", "goose"),
            ("Amp", "amp"),
            ("GitHub CLI", "gh"),
            ("VS Code", "code"),
            ("GitHub Copilot", "copilot"),
            ("Claude", "claude"),
            ("Cursor", "cursor"),
            ("Cursor", "cursor-agent"),
            ("Codex", "codex"),
            ("Gemini CLI", "gemini"),
            ("OpenCode", "opencode"),
            ("Windsurf", "windsurf"),
            ("Zed", "zed"),
            ("Docker", "docker"),
        ];
        let installed = tools
            .iter()
            .filter_map(|(label, exe)| find_binary_on_path(&[exe]).map(|_| label.to_string()))
            .collect();
        let mut extensions = BTreeSet::new();
        if let Some(home) = user_home_dir() {
            for folder in [
                ".vscode/extensions",
                ".vscode-insiders/extensions",
                ".cursor/extensions",
            ] {
                if let Ok(list) = home.join(folder).read_dir() {
                    for entry in list.flatten() {
                        let file = entry.file_name().to_string_lossy().to_lowercase();
                        if file.starts_with("github.copilot-") {
                            extensions.insert("GitHub Copilot".to_string());
                        }
                        if file.starts_with("anthropic.claude-code-") {
                            extensions.insert("Claude".to_string());
                        }
                    }
                }
            }
        }
        Inventory {
            installed,
            running: processes(&watches),
            extensions: extensions.into_iter().collect(),
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_desktop_and_custom_tools_without_substring_matches() {
        let names=running("\"Freebuff.exe\",\"567\"\nCodeBuff-Desktop.exe\nCodex.exe\nCursor.exe\nMy Agent.exe\nGitHubDesktop.exe\ncopilot.exe", &["My Agent".to_string()]);
        for item in [
            "Freebuff",
            "Codex",
            "Cursor",
            "My Agent",
            "GitHub Desktop",
            "GitHub Copilot",
        ] {
            assert!(names.iter().any(|n| n == item));
        }
        assert!(!names.contains(&"VS Code".to_string()));
        assert_eq!(running("/usr/bin/code\n", &[]), vec!["VS Code"]);
    }
}
