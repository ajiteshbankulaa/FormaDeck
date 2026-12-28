// SPDX-License-Identifier: MPL-2.0
//! Built-in Agent Nervous System (`formadeck-mcp`):
//! - File-claim locks to stop concurrent agents from clobbering each other.
//! - Shared project Blackboard for agent-to-agent notes, findings, and warnings.
//! - Structured `ask_human` broker routed to the Option C Attention Queue (or
//!   auto-fallback when running in `autonomous` / AFK mode).
//! - Structured agent-to-agent handoffs with SHA-256 verification receipts.
//! - Tamper-evident SHA-256 hash-chained audit trail with JSON/CSV export.
//! - Lightweight local MCP JSON-RPC 2.0 server over `http://127.0.0.1:17779/mcp`.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::bridge::{run_quick_command, user_home_dir};

pub const MCP_ADDR: &str = "127.0.0.1:17779";
pub const MCP_ENDPOINT: &str = "http://127.0.0.1:17779/mcp";
const DEFAULT_LOCK_TTL_MS: u64 = 15 * 60 * 1000;
const MAX_NOTES: usize = 120;
const MAX_HANDOFFS: usize = 60;
const MAX_QUESTIONS: usize = 60;
const MAX_AUDIT: usize = 300;
const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn norm_project(path: &str) -> String {
    path.trim().replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn norm_file(path: &str) -> String {
    path.trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_lowercase()
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileLock {
    pub id: String,
    pub project_path: String,
    pub files: Vec<String>,
    pub owner_agent: String,
    pub reason: String,
    pub claimed_at_ms: u64,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlackboardNote {
    pub id: String,
    pub project_path: String,
    pub author_agent: String,
    pub kind: String,
    pub body: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmQuestion {
    pub id: String,
    pub project_path: String,
    pub agent: String,
    pub question: String,
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default)]
    pub fallback_if_away: Option<String>,
    pub status: String,
    #[serde(default)]
    pub answer: Option<String>,
    pub created_at_ms: u64,
    #[serde(default)]
    pub answered_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationReceipt {
    pub command: String,
    pub ok: bool,
    pub exit_code: i32,
    pub summary: String,
    pub hash: String,
    pub verified_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmHandoff {
    pub id: String,
    pub project_path: String,
    pub from_agent: String,
    pub to_agent: String,
    pub spec: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub verify_cmd: Option<String>,
    pub status: String,
    #[serde(default)]
    pub receipt: Option<VerificationReceipt>,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: String,
    pub seq: u64,
    pub prev_hash: String,
    pub hash: String,
    pub timestamp_ms: u64,
    pub actor: String,
    pub action: String,
    pub project_path: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmSnapshot {
    pub mode: String,
    pub endpoint: String,
    #[serde(default)]
    pub connected_agents: Vec<String>,
    #[serde(default)]
    pub last_activity_ms: u64,
    pub locks: Vec<FileLock>,
    pub notes: Vec<BlackboardNote>,
    pub questions: Vec<SwarmQuestion>,
    pub handoffs: Vec<SwarmHandoff>,
    pub audit: Vec<AuditEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwarmState {
    mode: String,
    seq: u64,
    #[serde(default)]
    connected_agents: Vec<String>,
    #[serde(default)]
    last_activity_ms: u64,
    locks: Vec<FileLock>,
    notes: Vec<BlackboardNote>,
    questions: Vec<SwarmQuestion>,
    handoffs: Vec<SwarmHandoff>,
    audit: Vec<AuditEntry>,
}

impl Default for SwarmState {
    fn default() -> Self {
        Self {
            mode: "hitl".to_string(),
            seq: 0,
            connected_agents: Vec::new(),
            last_activity_ms: 0,
            locks: Vec::new(),
            notes: Vec::new(),
            questions: Vec::new(),
            handoffs: Vec::new(),
            audit: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub struct SwarmHub {
    state: Arc<Mutex<SwarmState>>,
    store_path: Option<PathBuf>,
}

impl SwarmHub {
    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            state: Arc::new(Mutex::new(SwarmState::default())),
            store_path: None,
        }
    }

    pub fn load_default() -> Self {
        let store_path = user_home_dir().map(|h| h.join(".uiflow").join("swarm_state.json"));
        let state = store_path
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<SwarmState>(&raw).ok())
            .unwrap_or_default();
        Self {
            state: Arc::new(Mutex::new(state)),
            store_path,
        }
    }

    fn persist(&self, state: &SwarmState) {
        let Some(path) = &self.store_path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(state) {
            let _ = fs::write(path, json);
        }
    }

    fn append_audit(
        state: &mut SwarmState,
        actor: &str,
        action: &str,
        project_path: &str,
        summary: &str,
    ) {
        let ts = now_ms();
        state.seq += 1;
        let seq = state.seq;
        let prev_hash = state
            .audit
            .last()
            .map(|a| a.hash.clone())
            .unwrap_or_else(|| GENESIS_HASH.to_string());
        let payload = format!("{seq}|{prev_hash}|{ts}|{actor}|{action}|{project_path}|{summary}");
        let hash = sha256_hex(&payload);
        state.audit.push(AuditEntry {
            id: format!("aud-{seq}"),
            seq,
            prev_hash,
            hash,
            timestamp_ms: ts,
            actor: actor.to_string(),
            action: action.to_string(),
            project_path: project_path.to_string(),
            summary: summary.to_string(),
        });
        if state.audit.len() > MAX_AUDIT {
            let drop = state.audit.len() - MAX_AUDIT;
            state.audit.drain(0..drop);
        }
    }

    fn prune_expired(state: &mut SwarmState, now: u64) {
        state.locks.retain(|l| l.expires_at_ms > now);
    }

    pub fn record_mcp_agent(&self, agent: &str) {
        let trimmed = agent.trim();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.last_activity_ms = now_ms();
        if !trimmed.is_empty() && !state.connected_agents.iter().any(|a| a.eq_ignore_ascii_case(trimmed)) {
            state.connected_agents.push(trimmed.to_string());
            if state.connected_agents.len() > 12 {
                let drop = state.connected_agents.len() - 12;
                state.connected_agents.drain(0..drop);
            }
        }
        self.persist(&state);
    }

    pub fn snapshot(&self) -> SwarmSnapshot {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        Self::prune_expired(&mut state, now);
        SwarmSnapshot {
            mode: state.mode.clone(),
            endpoint: MCP_ENDPOINT.to_string(),
            connected_agents: state.connected_agents.clone(),
            last_activity_ms: state.last_activity_ms,
            locks: state.locks.clone(),
            notes: state.notes.iter().rev().cloned().collect(),
            questions: state.questions.iter().rev().cloned().collect(),
            handoffs: state.handoffs.iter().rev().cloned().collect(),
            audit: state.audit.iter().rev().cloned().collect(),
        }
    }

    pub fn set_mode(&self, mode: String) -> Result<String, String> {
        let normalized = match mode.trim().to_lowercase().as_str() {
            "hitl" | "in-the-loop" => "hitl",
            "autonomous" | "afk" => "autonomous",
            other => return Err(format!("Unsupported swarm mode '{other}'")),
        };
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.mode = normalized.to_string();
        Self::append_audit(
            &mut state,
            "human",
            "swarm.mode",
            "",
            &format!("Switched mode to {normalized}"),
        );
        self.persist(&state);
        Ok(state.mode.clone())
    }

    pub fn claim_files(
        &self,
        project_path: &str,
        owner_agent: &str,
        files: Vec<String>,
        reason: &str,
        ttl_ms: Option<u64>,
    ) -> Result<FileLock, String> {
        let cleaned: Vec<String> = files
            .into_iter()
            .map(|f| f.trim().replace('\\', "/"))
            .filter(|f| !f.is_empty())
            .collect();
        if cleaned.is_empty() {
            return Err("No files provided to claim.".to_string());
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        Self::prune_expired(&mut state, now);

        let proj_key = norm_project(project_path);
        for existing in &state.locks {
            if norm_project(&existing.project_path) != proj_key {
                continue;
            }
            if existing.owner_agent.eq_ignore_ascii_case(owner_agent) {
                continue;
            }
            for wanted in &cleaned {
                let wn = norm_file(wanted);
                if existing.files.iter().any(|ef| norm_file(ef) == wn) {
                    return Err(format!(
                        "Conflict: '{wanted}' is locked by {} ({})",
                        existing.owner_agent, existing.reason
                    ));
                }
            }
        }

        let lock = FileLock {
            id: format!("lock-{}-{}", now, state.seq + 1),
            project_path: project_path.trim().to_string(),
            files: cleaned.clone(),
            owner_agent: owner_agent.trim().to_string(),
            reason: if reason.trim().is_empty() {
                "Editing".to_string()
            } else {
                reason.trim().to_string()
            },
            claimed_at_ms: now,
            expires_at_ms: now + ttl_ms.unwrap_or(DEFAULT_LOCK_TTL_MS),
        };
        Self::append_audit(
            &mut state,
            owner_agent,
            "lock.claim",
            project_path,
            &format!("Claimed {} file(s): {}", cleaned.len(), cleaned.join(", ")),
        );
        state.locks.push(lock.clone());
        self.persist(&state);
        Ok(lock)
    }

    pub fn release_files(
        &self,
        project_path: &str,
        owner_agent: &str,
        files: Option<Vec<String>>,
    ) -> usize {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let proj_key = norm_project(project_path);
        let before = state.locks.len();
        state.locks.retain(|l| {
            let same_proj = proj_key.is_empty() || norm_project(&l.project_path) == proj_key;
            let same_owner = l.owner_agent.eq_ignore_ascii_case(owner_agent);
            if !(same_proj && same_owner) {
                return true;
            }
            if let Some(ref targets) = files {
                let target_norms: Vec<String> = targets.iter().map(|f| norm_file(f)).collect();
                !l.files.iter().any(|ef| target_norms.contains(&norm_file(ef)))
            } else {
                false
            }
        });
        let removed = before.saturating_sub(state.locks.len());
        if removed > 0 {
            Self::append_audit(
                &mut state,
                owner_agent,
                "lock.release",
                project_path,
                &format!("Released {removed} lock(s)"),
            );
            self.persist(&state);
        }
        removed
    }

    pub fn release_lock_by_id(&self, lock_id: &str) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let before = state.locks.len();
        let mut removed_info = None;
        state.locks.retain(|l| {
            if l.id == lock_id {
                removed_info = Some((l.project_path.clone(), l.files.join(", ")));
                false
            } else {
                true
            }
        });
        let removed = state.locks.len() < before;
        if let Some((proj, files)) = removed_info {
            Self::append_audit(
                &mut state,
                "human",
                "lock.force_release",
                &proj,
                &format!("Released lock {lock_id} ({files})"),
            );
            self.persist(&state);
        }
        removed
    }

    pub fn list_locks(&self, project_path: Option<&str>) -> Vec<FileLock> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::prune_expired(&mut state, now_ms());
        match project_path.filter(|p| !p.trim().is_empty()) {
            Some(p) => {
                let k = norm_project(p);
                state
                    .locks
                    .iter()
                    .filter(|l| norm_project(&l.project_path) == k)
                    .cloned()
                    .collect()
            }
            None => state.locks.clone(),
        }
    }

    pub fn post_note(
        &self,
        project_path: &str,
        author_agent: &str,
        kind: &str,
        body: &str,
        tags: Vec<String>,
    ) -> Result<BlackboardNote, String> {
        if body.trim().is_empty() {
            return Err("Note body cannot be empty.".to_string());
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let ts = now_ms();
        let note = BlackboardNote {
            id: format!("note-{}-{}", ts, state.seq + 1),
            project_path: project_path.trim().to_string(),
            author_agent: author_agent.trim().to_string(),
            kind: match kind.trim().to_lowercase().as_str() {
                "decision" | "warning" | "handoff" | "finding" => kind.trim().to_lowercase(),
                _ => "finding".to_string(),
            },
            body: body.trim().to_string(),
            tags,
            created_at_ms: ts,
        };
        Self::append_audit(
            &mut state,
            author_agent,
            "blackboard.post",
            project_path,
            &format!("[{}] {}", note.kind, truncate(&note.body, 96)),
        );
        state.notes.push(note.clone());
        if state.notes.len() > MAX_NOTES {
            let drop = state.notes.len() - MAX_NOTES;
            state.notes.drain(0..drop);
        }
        self.persist(&state);
        Ok(note)
    }

    pub fn read_blackboard(&self, project_path: Option<&str>, limit: usize) -> Vec<BlackboardNote> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let take = limit.clamp(1, MAX_NOTES);
        let key = project_path.map(norm_project).unwrap_or_default();
        state
            .notes
            .iter()
            .rev()
            .filter(|n| key.is_empty() || norm_project(&n.project_path) == key)
            .take(take)
            .cloned()
            .collect()
    }

    pub fn ask_human(
        &self,
        project_path: &str,
        agent: &str,
        question: &str,
        choices: Vec<String>,
        fallback_if_away: Option<String>,
    ) -> Result<SwarmQuestion, String> {
        if question.trim().is_empty() {
            return Err("Question text cannot be empty.".to_string());
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let ts = now_ms();
        let fallback_clean = fallback_if_away.and_then(|s| {
            let t = s.trim().to_string();
            (!t.is_empty()).then_some(t)
        });
        let auto_apply = state.mode == "autonomous" && fallback_clean.is_some();
        let q = SwarmQuestion {
            id: format!("q-{}-{}", ts, state.seq + 1),
            project_path: project_path.trim().to_string(),
            agent: agent.trim().to_string(),
            question: question.trim().to_string(),
            choices,
            fallback_if_away: fallback_clean.clone(),
            status: if auto_apply { "auto_fallback" } else { "pending" }.to_string(),
            answer: if auto_apply { fallback_clean.clone() } else { None },
            created_at_ms: ts,
            answered_at_ms: auto_apply.then_some(ts),
        };
        Self::append_audit(
            &mut state,
            agent,
            if auto_apply { "question.auto_fallback" } else { "question.asked" },
            project_path,
            &truncate(&q.question, 96),
        );
        state.questions.push(q.clone());
        if state.questions.len() > MAX_QUESTIONS {
            let drop = state.questions.len() - MAX_QUESTIONS;
            state.questions.drain(0..drop);
        }
        self.persist(&state);
        if !auto_apply {
            crate::escalation::dispatch_if_enabled(
                "question",
                &format!("{} needs input", agent),
                &q.question,
                project_path,
            );
        }
        Ok(q)
    }

    pub fn get_question(&self, id: &str) -> Option<SwarmQuestion> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.questions.iter().find(|q| q.id == id).cloned()
    }

    pub fn list_handoffs(
        &self,
        project_path: Option<&str>,
        to_agent: Option<&str>,
    ) -> Vec<SwarmHandoff> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let pkey = project_path.map(norm_project).unwrap_or_default();
        let target = to_agent.map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();
        state
            .handoffs
            .iter()
            .rev()
            .filter(|h| {
                (pkey.is_empty() || norm_project(&h.project_path) == pkey)
                    && (target.is_empty() || h.to_agent.to_ascii_lowercase() == target)
            })
            .cloned()
            .collect()
    }

    pub fn answer_question(&self, id: &str, answer: &str) -> Result<SwarmQuestion, String> {
        let trimmed = answer.trim();
        if trimmed.is_empty() {
            return Err("Answer cannot be empty.".to_string());
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let ts = now_ms();
        let idx = state
            .questions
            .iter()
            .position(|q| q.id == id)
            .ok_or_else(|| "Question not found.".to_string())?;
        let updated = {
            let q = &mut state.questions[idx];
            q.status = "answered".to_string();
            q.answer = Some(trimmed.to_string());
            q.answered_at_ms = Some(ts);
            q.clone()
        };
        Self::append_audit(
            &mut state,
            "human",
            "question.answered",
            &updated.project_path,
            &format!("Answered {}: {}", updated.agent, truncate(trimmed, 80)),
        );
        self.persist(&state);
        Ok(updated)
    }

    pub fn dismiss_question(&self, id: &str) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(q) = state.questions.iter_mut().find(|q| q.id == id) {
            q.status = "dismissed".to_string();
            q.answered_at_ms = Some(now_ms());
            self.persist(&state);
            return true;
        }
        false
    }

    pub fn delegate_handoff(
        &self,
        project_path: &str,
        from_agent: &str,
        to_agent: &str,
        spec: &str,
        files: Vec<String>,
        verify_cmd: Option<String>,
    ) -> Result<SwarmHandoff, String> {
        if spec.trim().is_empty() {
            return Err("Handoff spec cannot be empty.".to_string());
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let ts = now_ms();
        let h = SwarmHandoff {
            id: format!("ho-{}-{}", ts, state.seq + 1),
            project_path: project_path.trim().to_string(),
            from_agent: from_agent.trim().to_string(),
            to_agent: to_agent.trim().to_string(),
            spec: spec.trim().to_string(),
            files,
            verify_cmd: verify_cmd.and_then(|c| {
                let t = c.trim().to_string();
                (!t.is_empty()).then_some(t)
            }),
            status: "queued".to_string(),
            receipt: None,
            created_at_ms: ts,
        };
        Self::append_audit(
            &mut state,
            from_agent,
            "handoff.delegated",
            project_path,
            &format!("{} -> {}: {}", from_agent, to_agent, truncate(&h.spec, 80)),
        );
        state.handoffs.push(h.clone());
        if state.handoffs.len() > MAX_HANDOFFS {
            let drop = state.handoffs.len() - MAX_HANDOFFS;
            state.handoffs.drain(0..drop);
        }
        self.persist(&state);
        Ok(h)
    }

    pub fn verify_task(
        &self,
        project_path: &str,
        command: &str,
        handoff_id: Option<&str>,
    ) -> Result<VerificationReceipt, String> {
        let cmd = command.trim();
        if cmd.is_empty() {
            return Err("Verification command cannot be empty.".to_string());
        }
        let result = run_quick_command(
            cmd.to_string(),
            Some("shell".to_string()),
            (!project_path.trim().is_empty()).then(|| project_path.trim().to_string()),
        )?;
        let ts = now_ms();
        let combined = if result.stdout.trim().is_empty() {
            result.stderr.trim()
        } else {
            result.stdout.trim()
        };
        let summary = truncate(combined, 200);
        let hash = sha256_hex(&format!("{project_path}|{cmd}|{}|{ts}|{summary}", result.exit_code));
        let receipt = VerificationReceipt {
            command: cmd.to_string(),
            ok: result.ok,
            exit_code: result.exit_code,
            summary,
            hash,
            verified_at_ms: ts,
        };
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hid) = handoff_id {
            if let Some(h) = state.handoffs.iter_mut().find(|h| h.id == hid) {
                h.status = if receipt.ok { "verified" } else { "failed" }.to_string();
                h.receipt = Some(receipt.clone());
            }
        }
        Self::append_audit(
            &mut state,
            "verifier",
            if receipt.ok { "verify.passed" } else { "verify.failed" },
            project_path,
            &format!("`{cmd}` exit {}", receipt.exit_code),
        );
        self.persist(&state);
        Ok(receipt)
    }

    pub fn verify_audit_chain(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut expected_prev: Option<String> = None;
        for entry in &state.audit {
            if let Some(prev) = &expected_prev {
                if &entry.prev_hash != prev {
                    return false;
                }
            }
            let payload = format!(
                "{}|{}|{}|{}|{}|{}|{}",
                entry.seq,
                entry.prev_hash,
                entry.timestamp_ms,
                entry.actor,
                entry.action,
                entry.project_path,
                entry.summary
            );
            if sha256_hex(&payload) != entry.hash {
                return false;
            }
            expected_prev = Some(entry.hash.clone());
        }
        true
    }

    pub fn export_audit(&self, format: &str) -> Result<String, String> {
        let valid = self.verify_audit_chain();
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match format.trim().to_lowercase().as_str() {
            "csv" => {
                let mut out = String::from("seq,timestamp_ms,actor,action,project_path,summary,hash\n");
                for e in &state.audit {
                    let s = e.summary.replace('"', "\"\"");
                    let p = e.project_path.replace('"', "\"\"");
                    out.push_str(&format!(
                        "{},{},{},{},\"{}\",\"{}\",{}\n",
                        e.seq, e.timestamp_ms, e.actor, e.action, p, s, e.hash
                    ));
                }
                Ok(out)
            }
            "json" => serde_json::to_string_pretty(&json!({
                "chainValid": valid,
                "count": state.audit.len(),
                "entries": state.audit,
            }))
            .map_err(|e| e.to_string()),
            other => Err(format!("Unsupported export format '{other}'")),
        }
    }
}

fn truncate(s: &str, max: usize) -> String {
    let clean = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max {
        clean
    } else {
        let mut out: String = clean.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn mcp_tools_list() -> Value {
    json!({
        "tools": [
            {
                "name": "claim_files",
                "description": "Acquire an advisory file-claim lock in FormaDeck before editing shared files.",
                "inputSchema": {
                    "type": "object",
                    "required": ["projectPath", "ownerAgent", "files"],
                    "properties": {
                        "projectPath": { "type": "string" },
                        "ownerAgent": { "type": "string" },
                        "files": { "type": "array", "items": { "type": "string" } },
                        "reason": { "type": "string" }
                    }
                }
            },
            {
                "name": "release_files",
                "description": "Release previously claimed file locks.",
                "inputSchema": {
                    "type": "object",
                    "required": ["projectPath", "ownerAgent"],
                    "properties": {
                        "projectPath": { "type": "string" },
                        "ownerAgent": { "type": "string" },
                        "files": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            {
                "name": "list_locks",
                "description": "List active file-claim locks for a project.",
                "inputSchema": {
                    "type": "object",
                    "properties": { "projectPath": { "type": "string" } }
                }
            },
            {
                "name": "post_note",
                "description": "Post a finding, decision, warning, or handoff note to the shared project Blackboard.",
                "inputSchema": {
                    "type": "object",
                    "required": ["projectPath", "authorAgent", "body"],
                    "properties": {
                        "projectPath": { "type": "string" },
                        "authorAgent": { "type": "string" },
                        "kind": { "type": "string", "enum": ["finding", "decision", "warning", "handoff"] },
                        "body": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            {
                "name": "read_blackboard",
                "description": "Read recent notes posted by other agents on the project Blackboard.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "projectPath": { "type": "string" },
                        "limit": { "type": "integer" }
                    }
                }
            },
            {
                "name": "ask_human",
                "description": "Route a structured question with optional choices and AFK fallback to the FormaDeck Option C Attention Queue.",
                "inputSchema": {
                    "type": "object",
                    "required": ["projectPath", "agent", "question"],
                    "properties": {
                        "projectPath": { "type": "string" },
                        "agent": { "type": "string" },
                        "question": { "type": "string" },
                        "choices": { "type": "array", "items": { "type": "string" } },
                        "fallbackIfAway": { "type": "string" }
                    }
                }
            },
            {
                "name": "get_question_answer",
                "description": "Poll the status and human answer for a question created via ask_human.",
                "inputSchema": {
                    "type": "object",
                    "required": ["questionId"],
                    "properties": {
                        "questionId": { "type": "string" }
                    }
                }
            },
            {
                "name": "delegate_handoff",
                "description": "Publish a structured handoff task for another agent with optional verification command.",
                "inputSchema": {
                    "type": "object",
                    "required": ["projectPath", "fromAgent", "toAgent", "spec"],
                    "properties": {
                        "projectPath": { "type": "string" },
                        "fromAgent": { "type": "string" },
                        "toAgent": { "type": "string" },
                        "spec": { "type": "string" },
                        "files": { "type": "array", "items": { "type": "string" } },
                        "verifyCmd": { "type": "string" }
                    }
                }
            },
            {
                "name": "list_handoffs",
                "description": "List queued or verified handoffs delegated via delegate_handoff.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "projectPath": { "type": "string" },
                        "toAgent": { "type": "string" }
                    }
                }
            },
            {
                "name": "verify_task",
                "description": "Run a project verification command and record a SHA-256 pass/fail receipt.",
                "inputSchema": {
                    "type": "object",
                    "required": ["projectPath", "command"],
                    "properties": {
                        "projectPath": { "type": "string" },
                        "command": { "type": "string" },
                        "handoffId": { "type": "string" }
                    }
                }
            }
        ]
    })
}

pub fn is_repo_mcp_connected(repo_root: &str) -> bool {
    let root = PathBuf::from(repo_root.trim());
    if repo_root.trim().is_empty() || !root.is_dir() {
        return false;
    }
    let path = root.join(".mcp.json");
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    val.pointer("/mcpServers/formadeck").is_some()
}

pub fn connect_repo_mcp(repo_root: &str) -> Result<String, String> {
    let root = PathBuf::from(repo_root.trim());
    if repo_root.trim().is_empty() || !root.is_dir() {
        return Err("Select a valid project folder first.".to_string());
    }
    let path = root.join(".mcp.json");
    let mut doc: Value = if path.is_file() {
        let raw = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        serde_json::from_str(&raw).map_err(|e| format!("Existing .mcp.json is invalid JSON: {e}"))?
    } else {
        json!({})
    };
    let Some(obj) = doc.as_object_mut() else {
        return Err("Existing .mcp.json root must be a JSON object.".to_string());
    };
    let servers = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| json!({}));
    let Some(servers_obj) = servers.as_object_mut() else {
        return Err("Existing .mcp.json `mcpServers` field must be a JSON object.".to_string());
    };
    servers_obj.insert("formadeck".to_string(), json!({ "url": MCP_ENDPOINT }));
    let formatted = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    fs::write(&path, format!("{formatted}\n")).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

fn handle_mcp_call(hub: &SwarmHub, name: &str, args: &Value) -> Result<Value, String> {
    let str_arg = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let arr_arg = |k: &str| -> Vec<String> {
        args.get(k)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    for key in ["ownerAgent", "authorAgent", "agent", "fromAgent"] {
        let val = str_arg(key);
        if !val.trim().is_empty() {
            hub.record_mcp_agent(&val);
            break;
        }
    }
    match name {
        "claim_files" => {
            let lock = hub.claim_files(
                &str_arg("projectPath"),
                &str_arg("ownerAgent"),
                arr_arg("files"),
                &str_arg("reason"),
                None,
            )?;
            serde_json::to_value(lock).map_err(|e| e.to_string())
        }
        "release_files" => {
            let files = args.get("files").and_then(Value::as_array).map(|_| arr_arg("files"));
            let removed = hub.release_files(&str_arg("projectPath"), &str_arg("ownerAgent"), files);
            Ok(json!({ "released": removed }))
        }
        "list_locks" => {
            let p = str_arg("projectPath");
            let locks = hub.list_locks((!p.is_empty()).then_some(p.as_str()));
            serde_json::to_value(locks).map_err(|e| e.to_string())
        }
        "post_note" => {
            let note = hub.post_note(
                &str_arg("projectPath"),
                &str_arg("authorAgent"),
                &str_arg("kind"),
                &str_arg("body"),
                arr_arg("tags"),
            )?;
            serde_json::to_value(note).map_err(|e| e.to_string())
        }
        "read_blackboard" => {
            let p = str_arg("projectPath");
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
            let notes = hub.read_blackboard((!p.is_empty()).then_some(p.as_str()), limit);
            serde_json::to_value(notes).map_err(|e| e.to_string())
        }
        "ask_human" => {
            let q = hub.ask_human(
                &str_arg("projectPath"),
                &str_arg("agent"),
                &str_arg("question"),
                arr_arg("choices"),
                args.get("fallbackIfAway").and_then(Value::as_str).map(str::to_string),
            )?;
            serde_json::to_value(q).map_err(|e| e.to_string())
        }
        "get_question_answer" => {
            let qid = str_arg("questionId");
            let q = hub
                .get_question(&qid)
                .ok_or_else(|| format!("Question '{qid}' not found."))?;
            Ok(json!({
                "id": q.id,
                "status": q.status,
                "answer": q.answer,
                "answeredAtMs": q.answered_at_ms,
            }))
        }
        "delegate_handoff" => {
            let h = hub.delegate_handoff(
                &str_arg("projectPath"),
                &str_arg("fromAgent"),
                &str_arg("toAgent"),
                &str_arg("spec"),
                arr_arg("files"),
                args.get("verifyCmd").and_then(Value::as_str).map(str::to_string),
            )?;
            serde_json::to_value(h).map_err(|e| e.to_string())
        }
        "list_handoffs" => {
            let p = str_arg("projectPath");
            let t = str_arg("toAgent");
            let list = hub.list_handoffs(
                (!p.is_empty()).then_some(p.as_str()),
                (!t.is_empty()).then_some(t.as_str()),
            );
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "verify_task" => {
            let r = hub.verify_task(
                &str_arg("projectPath"),
                &str_arg("command"),
                args.get("handoffId").and_then(Value::as_str),
            )?;
            serde_json::to_value(r).map_err(|e| e.to_string())
        }
        other => Err(format!("Unknown tool '{other}'")),
    }
}

fn handle_json_rpc(hub: &SwarmHub, body: &str) -> Value {
    let Ok(req) = serde_json::from_str::<Value>(body) else {
        return json!({
            "jsonrpc": "2.0",
            "id": Value::Null,
            "error": { "code": -32700, "message": "Invalid JSON" }
        });
    };
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "formadeck-mcp", "version": "0.1.0" }
            }
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": mcp_tools_list()
        }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match handle_mcp_call(hub, name, &args) {
                Ok(data) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": serde_json::to_string_pretty(&data).unwrap_or_default() }],
                        "isError": false
                    }
                }),
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": msg }],
                        "isError": true
                    }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {method}") }
        }),
    }
}

fn write_http_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) {
    let bytes = body.as_bytes();
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(bytes);
}

fn handle_client(mut stream: TcpStream, hub: &SwarmHub) {
    const MAX_REQ_BYTES: usize = 512 * 1024;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
    let mut buf: Vec<u8> = Vec::with_capacity(4096);
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() >= MAX_REQ_BYTES {
            write_http_response(
                &mut stream,
                "413 Payload Too Large",
                "application/json",
                r#"{"error":"request too large"}"#,
            );
            return;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let request_line = head.lines().next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut content_length: usize = 0;
    let mut wants_continue = false;
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0).min(MAX_REQ_BYTES);
            } else if key == "expect" && val.to_ascii_lowercase().contains("100-continue") {
                wants_continue = true;
            }
        }
    }
    if wants_continue {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        let _ = stream.flush();
    }
    let body_start = header_end + 4;
    let target_len = (body_start + content_length).min(MAX_REQ_BYTES);
    while buf.len() < target_len {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let take = n.min(MAX_REQ_BYTES.saturating_sub(buf.len()));
                buf.extend_from_slice(&chunk[..take]);
            }
        }
    }
    let body_end = if content_length > 0 {
        (body_start + content_length).min(buf.len())
    } else {
        buf.len()
    };
    let body = String::from_utf8_lossy(&buf[body_start..body_end]);

    if method == "GET" && path == "/health" {
        write_http_response(
            &mut stream,
            "200 OK",
            "application/json",
            r#"{"service":"formadeck-mcp","status":"ok"}"#,
        );
        return;
    }
    if method == "POST" && path == "/mcp" {
        let resp = handle_json_rpc(hub, &body);
        let text = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string());
        write_http_response(&mut stream, "200 OK", "application/json", &text);
        return;
    }
    write_http_response(&mut stream, "404 Not Found", "application/json", r#"{"error":"not found"}"#);
}

/// Starts the local `formadeck-mcp` loopback HTTP server on `127.0.0.1:17779`.
pub fn spawn_mcp_http_server(hub: SwarmHub) {
    let _ = std::thread::Builder::new()
        .name("formadeck-mcp".to_string())
        .spawn(move || {
            let Ok(listener) = TcpListener::bind(MCP_ADDR) else {
                eprintln!("formadeck-mcp: could not bind {MCP_ADDR} (already in use)");
                return;
            };
            for stream in listener.incoming().flatten() {
                let hub_clone = hub.clone();
                let _ = std::thread::spawn(move || handle_client(stream, &hub_clone));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_lock_prevents_cross_agent_conflict_and_allows_release() {
        let hub = SwarmHub::in_memory();
        let lock = hub
            .claim_files(r"C:\dev\app", "codex", vec!["src/auth.ts".into()], "Refactor", None)
            .expect("codex lock");
        assert_eq!(lock.owner_agent, "codex");

        let err = hub
            .claim_files("c:/dev/app", "claude", vec!["./src/auth.ts".into()], "Edit", None)
            .expect_err("claude should conflict");
        assert!(err.contains("Conflict"));
        assert!(err.contains("codex"));

        assert_eq!(hub.release_files(r"C:\dev\app", "codex", None), 1);
        assert!(hub
            .claim_files("c:/dev/app", "claude", vec!["src/auth.ts".into()], "Edit", None)
            .is_ok());
    }

    #[test]
    fn ask_human_auto_falls_back_in_autonomous_mode_and_queues_in_hitl() {
        let hub = SwarmHub::in_memory();
        let q1 = hub
            .ask_human(
                r"C:\dev\app",
                "codex",
                "Which DB adapter?",
                vec!["postgres".into(), "sqlite".into()],
                Some("sqlite".into()),
            )
            .unwrap();
        assert_eq!(q1.status, "pending");
        assert!(q1.answer.is_none());

        hub.set_mode("autonomous".into()).unwrap();
        let q2 = hub
            .ask_human(
                r"C:\dev\app",
                "claude",
                "Use default port?",
                vec!["yes".into(), "no".into()],
                Some("yes".into()),
            )
            .unwrap();
        assert_eq!(q2.status, "auto_fallback");
        assert_eq!(q2.answer.as_deref(), Some("yes"));
    }

    #[test]
    fn audit_chain_links_hashes_across_events() {
        let hub = SwarmHub::in_memory();
        hub.claim_files(r"C:\dev\app", "codex", vec!["a.ts".into()], "Work", None).unwrap();
        hub.post_note(r"C:\dev\app", "codex", "finding", "Found bug", vec![]).unwrap();
        hub.delegate_handoff(
            r"C:\dev\app",
            "codex",
            "claude",
            "Review patch",
            vec!["a.ts".into()],
            Some("npm test".into()),
        )
        .unwrap();
        assert!(hub.verify_audit_chain());
        let csv = hub.export_audit("csv").unwrap();
        assert!(csv.contains("lock.claim"));
        assert!(csv.contains("blackboard.post"));
        assert!(csv.contains("handoff.delegated"));
    }

    #[test]
    fn mcp_get_question_answer_and_list_handoffs_round_trip() {
        let hub = SwarmHub::in_memory();
        let q = hub
            .ask_human(r"C:\dev\app", "codex", "Ship?", vec!["yes".into(), "no".into()], None)
            .unwrap();
        let pending = handle_mcp_call(&hub, "get_question_answer", &json!({ "questionId": q.id })).unwrap();
        assert_eq!(pending["status"], "pending");
        assert!(pending["answer"].is_null());

        hub.answer_question(&q.id, "yes").unwrap();
        let answered = handle_mcp_call(&hub, "get_question_answer", &json!({ "questionId": q.id })).unwrap();
        assert_eq!(answered["status"], "answered");
        assert_eq!(answered["answer"], "yes");

        hub.delegate_handoff(
            r"C:\dev\app",
            "codex",
            "claude",
            "Verify UI",
            vec![],
            Some("npm test".into()),
        )
        .unwrap();
        let list = handle_mcp_call(&hub, "list_handoffs", &json!({ "toAgent": "claude" })).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 1);
    }

    #[test]
    fn connect_repo_mcp_merges_without_clobbering_existing_servers() {
        let dir = std::env::temp_dir().join(format!(
            "fd-mcp-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(".mcp.json"),
            r#"{"mcpServers":{"other":{"url":"http://127.0.0.1:9999/mcp"}}}"#,
        )
        .unwrap();
        let dir_str = dir.to_str().unwrap();
        assert!(!is_repo_mcp_connected(dir_str));
        connect_repo_mcp(dir_str).unwrap();
        assert!(is_repo_mcp_connected(dir_str));

        let parsed: Value = serde_json::from_str(&fs::read_to_string(dir.join(".mcp.json")).unwrap()).unwrap();
        assert!(parsed.pointer("/mcpServers/other/url").is_some());
        assert_eq!(
            parsed.pointer("/mcpServers/formadeck/url").and_then(Value::as_str),
            Some(MCP_ENDPOINT)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tracks_connected_mcp_agents() {
        let hub = SwarmHub::in_memory();
        handle_mcp_call(
            &hub,
            "post_note",
            &json!({ "projectPath": "C:/repo", "authorAgent": "codex", "body": "Ready" }),
        )
        .unwrap();
        handle_mcp_call(
            &hub,
            "post_note",
            &json!({ "projectPath": "C:/repo", "authorAgent": "CODEX", "body": "Still ready" }),
        )
        .unwrap();
        let snap = hub.snapshot();
        assert_eq!(snap.connected_agents, vec!["codex"]);
        assert!(snap.last_activity_ms > 0);
    }

    #[test]
    fn http_server_handles_expect_100_continue_and_split_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hub = SwarmHub::in_memory();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle_client(stream, &hub);
        });

        let payload = r#"{"jsonrpc":"2.0","id":"t1","method":"tools/call","params":{"name":"list_locks","arguments":{"projectPath":"C:/repo"}}}"#;
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
        let headers = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nExpect: 100-continue\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        client.write_all(headers.as_bytes()).unwrap();
        client.flush().unwrap();

        let mut cont = [0u8; 64];
        let n = client.read(&mut cont).unwrap();
        let cont_str = String::from_utf8_lossy(&cont[..n]);
        assert!(cont_str.contains("100 Continue"), "got: {cont_str}");

        client.write_all(payload.as_bytes()).unwrap();
        client.flush().unwrap();

        let mut resp = String::new();
        client.read_to_string(&mut resp).unwrap();
        handle.join().unwrap();
        assert!(resp.contains("200 OK"), "got: {resp}");
        assert!(resp.contains("\"id\":\"t1\""), "got: {resp}");
        assert!(resp.contains("\"isError\":false"), "got: {resp}");
    }
}
