// SPDX-License-Identifier: MPL-2.0
//! Open-Core Entitlement & Offline License Verifier.
//!
//! Verifies signed `fdlic_v1.<base64url-json>.<hex-sha256>` tokens minted by the
//! commercial Stripe billing service (`services/billing/server.mjs`) and caches
//! the active entitlement locally for offline-first desktop operation.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::bridge::user_home_dir;

const DEFAULT_VERIFY_SALT: &str = "formadeck-dev-signing-key-change-in-prod";
const DEFAULT_BILLING_URL: &str = "https://billing.formadeck.dev";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LicensePayload {
    pub tier: String,
    pub email: String,
    pub seats: u32,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntitlementState {
    pub tier: String,
    pub email: String,
    pub seats: u32,
    pub expires_at_ms: u64,
    pub active: bool,
    pub features: Vec<String>,
    pub billing_url: String,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn license_path() -> Option<PathBuf> {
    user_home_dir().map(|h| h.join(".uiflow").join("license.json"))
}

fn signing_secret() -> String {
    std::env::var("FORMADECK_LICENSE_SECRET")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_VERIFY_SALT.to_string())
}

fn billing_url() -> String {
    std::env::var("FORMADECK_BILLING_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_BILLING_URL.to_string())
}

fn features_for_tier(tier: &str) -> Vec<String> {
    let mut list = vec![
        "edge_rail".into(),
        "session_sync".into(),
        "attention_queue".into(),
        "mcp_local_locks".into(),
    ];
    if tier == "pro" || tier == "team" {
        list.extend([
            "unlimited_swarm".into(),
            "blackboard".into(),
            "handoff_pipelines".into(),
            "rule_sync".into(),
            "autonomous_policies".into(),
            "remote_escalation".into(),
        ]);
    }
    if tier == "team" {
        list.extend([
            "compliance_audit_export".into(),
            "shared_team_policies".into(),
            "org_cost_dashboard".into(),
        ]);
    }
    list
}

fn free_state() -> EntitlementState {
    EntitlementState {
        tier: "free".to_string(),
        email: String::new(),
        seats: 1,
        expires_at_ms: 0,
        active: true,
        features: features_for_tier("free"),
        billing_url: billing_url(),
    }
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'-' | b'+' => Some(62),
            b'_' | b'/' => Some(63),
            _ => None,
        }
    };
    let bytes: Vec<u8> = input.bytes().filter(|&b| b != b'=').collect();
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in bytes {
        let v = val(b)? as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

fn compute_sig(payload_b64: &str, secret: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    hasher.update(b".");
    hasher.update(payload_b64.as_bytes());
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn verify_license_token(token: &str, secret: &str) -> Result<LicensePayload, String> {
    let parts: Vec<&str> = token.trim().split('.').collect();
    if parts.len() != 3 || parts[0] != "fdlic_v1" {
        return Err("Invalid license token format.".to_string());
    }
    let expected = compute_sig(parts[1], secret);
    if !constant_time_eq(&expected, &parts[2].to_lowercase()) {
        return Err("License signature mismatch.".to_string());
    }
    let decoded = base64url_decode(parts[1])
        .ok_or_else(|| "Invalid base64url payload.".to_string())?;
    let payload: LicensePayload =
        serde_json::from_slice(&decoded).map_err(|_| "Malformed license payload.".to_string())?;
    if !matches!(payload.tier.as_str(), "pro" | "team") {
        return Err("Unsupported license tier.".to_string());
    }
    if payload.expires_at_ms > 0 && payload.expires_at_ms < now_ms() {
        return Err("License token has expired.".to_string());
    }
    Ok(payload)
}

pub fn get_entitlements() -> EntitlementState {
    let Some(path) = license_path() else {
        return free_state();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return free_state();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return free_state();
    };
    let Some(token) = val.get("token").and_then(|v| v.as_str()) else {
        return free_state();
    };
    match verify_license_token(token, &signing_secret()) {
        Ok(p) => EntitlementState {
            features: features_for_tier(&p.tier),
            tier: p.tier,
            email: p.email,
            seats: p.seats.max(1),
            expires_at_ms: p.expires_at_ms,
            active: true,
            billing_url: billing_url(),
        },
        Err(_) => free_state(),
    }
}

pub fn activate_license(token: &str) -> Result<EntitlementState, String> {
    let p = verify_license_token(token, &signing_secret())?;
    let path = license_path().ok_or_else(|| "Home directory unavailable.".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let stored = serde_json::json!({ "token": token.trim() });
    fs::write(path, serde_json::to_string_pretty(&stored).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    Ok(EntitlementState {
        features: features_for_tier(&p.tier),
        tier: p.tier,
        email: p.email,
        seats: p.seats.max(1),
        expires_at_ms: p.expires_at_ms,
        active: true,
        billing_url: billing_url(),
    })
}

pub fn has_feature(feature: &str) -> bool {
    get_entitlements().features.iter().any(|f| f == feature)
}

pub fn require_feature(feature: &str, tier_label: &str) -> Result<(), String> {
    if has_feature(feature) {
        Ok(())
    } else {
        Err(format!(
            "Requires FormaDeck {tier_label} — activate a license in Settings → Alerts & Plan."
        ))
    }
}

pub fn clear_license() -> Result<EntitlementState, String> {
    if let Some(path) = license_path() {
        if path.is_file() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
    }
    Ok(free_state())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base64url_encode(data: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        let mut i = 0;
        while i < data.len() {
            let b0 = data[i] as u32;
            let b1 = if i + 1 < data.len() { data[i + 1] as u32 } else { 0 };
            let b2 = if i + 2 < data.len() { data[i + 2] as u32 } else { 0 };
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            if i + 1 < data.len() {
                out.push(TABLE[((n >> 6) & 63) as usize] as char);
            }
            if i + 2 < data.len() {
                out.push(TABLE[(n & 63) as usize] as char);
            }
            i += 3;
        }
        out
    }

    #[test]
    fn activates_signed_pro_and_team_tokens_and_rejects_tampered_tokens() {
        let secret = "unit-test-secret";
        let payload = LicensePayload {
            tier: "team".into(),
            email: "dev@example.com".into(),
            seats: 5,
            expires_at_ms: now_ms() + 86_400_000,
        };
        let b64 = base64url_encode(serde_json::to_string(&payload).unwrap().as_bytes());
        let sig = compute_sig(&b64, secret);
        let token = format!("fdlic_v1.{b64}.{sig}");

        let verified = verify_license_token(&token, secret).unwrap();
        assert_eq!(verified.tier, "team");
        assert_eq!(verified.seats, 5);
        assert!(features_for_tier("team").contains(&"compliance_audit_export".to_string()));

        assert!(verify_license_token(&token, "wrong-secret").is_err());
        let tampered = format!("fdlic_v1.{b64}.{}", "0".repeat(64));
        assert!(verify_license_token(&tampered, secret).is_err());
        assert!(!features_for_tier("free").contains(&"remote_escalation".to_string()));
        assert!(features_for_tier("pro").contains(&"remote_escalation".to_string()));
        assert!(features_for_tier("pro").contains(&"rule_sync".to_string()));
        assert!(!features_for_tier("pro").contains(&"compliance_audit_export".to_string()));
    }
}
