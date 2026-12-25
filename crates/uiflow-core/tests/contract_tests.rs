use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use uiflow_core::testing;
use uiflow_core::{
    derive_key_from_passphrase, generate_ed25519_keypair, hex_encode, sha256_hex, sign_ed25519,
    verify_audit_chain, verify_ed25519, AuditSink, CapabilityTier, InMemoryAuditSink,
    LocalE2eCipher, NoopSyncProvider, OssDefaultPolicyEvaluator, PolicyEffect, PolicyEvaluator,
    RegistryIndex, SyncEnvelope, SyncProvider, ThemeManifest, WorkflowManifest,
};

#[test]
fn theme_roundtrip_and_validation() {
    let theme = testing::sample_theme();
    theme.validate().expect("sample theme must validate");

    let json = serde_json::to_string_pretty(&theme).unwrap();
    let decoded: ThemeManifest = serde_json::from_str(&json).unwrap();
    assert_eq!(theme, decoded);
}

#[test]
fn avatar_all_six_formats_roundtrip_and_validate() {
    let avatars = testing::sample_avatar_all_formats();
    assert_eq!(avatars.len(), 6);
    for avatar in avatars {
        avatar.validate().expect("avatar format must validate");
        let json = serde_json::to_string(&avatar).unwrap();
        let decoded: uiflow_core::AvatarManifest = serde_json::from_str(&json).unwrap();
        assert_eq!(avatar, decoded);
    }
}

#[test]
fn workflow_roundtrip_and_validation() {
    let mut wf = testing::sample_workflow();
    wf.validate().expect("sample workflow must validate");

    let json = serde_json::to_string(&wf).unwrap();
    let decoded: WorkflowManifest = serde_json::from_str(&json).unwrap();
    assert_eq!(wf, decoded);

    // L3 shims must require opt-in
    wf.shims[0].opt_in_required = false;
    assert!(wf.validate().is_err());
}

#[test]
fn org_policy_ed25519_sign_verify_and_tamper_reject() {
    let (mut policy, _sk) = testing::sample_signed_org_policy();
    policy
        .verify_signature()
        .expect("freshly signed policy must verify");

    let json = serde_json::to_string(&policy).unwrap();
    let decoded: uiflow_core::OrgPolicy = serde_json::from_str(&json).unwrap();
    decoded.verify_signature().expect("roundtripped policy must verify");

    policy.autonomy_ceiling.require_signed_packages = false;
    assert!(policy.verify_signature().is_err());
}

#[test]
fn registry_index_sha256_and_ed25519_verification() {
    let (index, payload) = testing::sample_registry_index();
    index.validate().expect("registry index must validate");

    let pkg = &index.packages[0];
    index
        .verify_package_bytes(pkg, &payload)
        .expect("authentic payload must pass SHA-256 and Ed25519 checks");

    let mut tampered = payload.clone();
    tampered[0] ^= 0xff;
    assert!(index.verify_package_bytes(pkg, &tampered).is_err());

    let json = serde_json::to_string(&index).unwrap();
    let decoded: RegistryIndex = serde_json::from_str(&json).unwrap();
    assert_eq!(index, decoded);
}

#[test]
fn audit_chain_verification_and_tamper_detection() {
    let mut chain = testing::sample_audit_chain();
    verify_audit_chain(&chain).expect("sample chain must verify");

    chain[1].reason = "tampered".into();
    assert!(verify_audit_chain(&chain).is_err());
}

#[test]
fn crypto_e2e_cipher_and_ed25519_helpers() {
    let key = derive_key_from_passphrase("correct-horse-battery-staple", b"formadeck-salt");
    let plaintext = b"secret workspace profile";
    let aad = b"tenant:acme";

    let blob = LocalE2eCipher::encrypt(&key, plaintext, aad).expect("encrypt");
    let decrypted = LocalE2eCipher::decrypt(&key, &blob, aad).expect("decrypt");
    assert_eq!(decrypted, plaintext);

    // Wrong key & wrong AAD must fail authentication
    let wrong_key = LocalE2eCipher::generate_key();
    assert!(LocalE2eCipher::decrypt(&wrong_key, &blob, aad).is_err());
    assert!(LocalE2eCipher::decrypt(&key, &blob, b"tenant:other").is_err());

    let (sk, pk) = generate_ed25519_keypair();
    let sig = sign_ed25519(&sk, plaintext);
    verify_ed25519(&hex_encode(&pk), plaintext, &sig).expect("ed25519 verify");
}

#[tokio::test]
async fn oss_stubs_are_object_safe_and_functional() {
    let sink: Arc<dyn AuditSink> = Arc::new(InMemoryAuditSink::new());
    let sample = testing::sample_audit_chain();
    sink.append(sample[0].clone()).await.expect("append 0");
    sink.append(sample[1].clone()).await.expect("append 1");
    sink.verify_integrity().await.expect("chain integrity");

    let sync: Arc<dyn SyncProvider> = Arc::new(NoopSyncProvider);
    let key = LocalE2eCipher::generate_key();
    let blob = LocalE2eCipher::encrypt(&key, b"{}", b"ns").unwrap();
    let envelope = SyncEnvelope {
        namespace: "default".into(),
        version: 1,
        payload_sha256: sha256_hex(b"{}"),
        encrypted_blob: blob,
        updated_at_rfc3339: "2026-12-25T16:00:00Z".into(),
    };
    sync.push(&envelope).await.expect("noop push");
    assert!(sync.pull("default").await.expect("noop pull").is_none());

    let policy: Arc<dyn PolicyEvaluator> = Arc::new(OssDefaultPolicyEvaluator);
    let l1 = policy
        .evaluate("theme.apply", "terminal", CapabilityTier::L1Theme)
        .await
        .unwrap();
    assert_eq!(l1.effect, PolicyEffect::Allow);

    let l3 = policy
        .evaluate("shim.run", "workspace", CapabilityTier::L3Shim)
        .await
        .unwrap();
    assert_eq!(l3.effect, PolicyEffect::Escalate);
}

#[test]
fn frozen_json_schemas_parse_cleanly() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let schema_dir = manifest_dir.join("../../schemas");
    let expected = [
        ("theme.v1.json", "https://formadeck.dev/schemas/theme.v1.json"),
        ("avatar.v1.json", "https://formadeck.dev/schemas/avatar.v1.json"),
        ("workflow.v1.json", "https://formadeck.dev/schemas/workflow.v1.json"),
        ("org-policy.v1.json", "https://formadeck.dev/schemas/org-policy.v1.json"),
        ("registry.v1.json", "https://formadeck.dev/schemas/registry.v1.json"),
        ("audit-entry.v1.json", "https://formadeck.dev/schemas/audit-entry.v1.json"),
    ];

    for (file, expected_id) in expected {
        let path = schema_dir.join(file);
        let raw = fs::read_to_string(&path).expect("schema file must exist");
        let parsed: Value = serde_json::from_str(&raw).expect("schema must be valid JSON");
        assert_eq!(
            parsed.get("$id").and_then(Value::as_str),
            Some(expected_id),
            "unexpected $id in {file}"
        );
        assert!(parsed.get("title").is_some(), "missing title in {file}");
        assert_eq!(
            parsed.get("$schema").and_then(Value::as_str),
            Some("https://json-schema.org/draft/2020-12/schema")
        );
    }
}
