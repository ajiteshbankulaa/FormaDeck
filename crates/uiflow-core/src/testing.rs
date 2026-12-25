//! Reusable fixture builders for unit and integration tests across all crates.

use std::collections::BTreeMap;

use serde_json::{json, Map};

use crate::crypto::{generate_ed25519_keypair, hex_encode, sha256_hex, sign_ed25519};
use crate::types::{
    AnimatedContainer, AppearanceMode, AssetIntegrity, AuditActor, AuditActorKind, AuditDecision,
    AuditEntry, AuditPolicyConfig, AutonomyCeiling, AvatarFormat, AvatarManifest, AvatarState,
    CapabilityTier, ChatBubbleStyle, ChatDensity, ChatErgonomics, CompanionAnchor,
    CompanionConfig, EditorCursorStyle, EditorErgonomics, EscalationChannel,
    EscalationChannelKind, Event, EventMatcher, EventSeverity, HitBox, HootlMode, LoopMode,
    LottieRendererHint, MarketplaceTier, OrgPolicy, PackageKind, PolicyEffect, PolicyRule,
    PolicySignature, RegistryIndex, RegistryPackage, RegistrySigningKey, RiskLevel, ShaderKind,
    ShaderPass, ShimCommand, TerminalCursorStyle, TerminalErgonomics, ThemeErgonomics,
    ThemeManifest, ThemeTokens, ThemeTypography, VrmSpecVersion, WallpaperConfig, WallpaperFit,
    WallpaperKind, WorkflowAction, WorkflowManifest, WorkflowRule, WorkspaceMode, GENESIS_HASH,
};
use crate::SCHEMA_VERSION_V1;

/// Build a valid `L1_THEME` manifest fixture.
pub fn sample_theme() -> ThemeManifest {
    let mut uniforms = BTreeMap::new();
    uniforms.insert("intensity".to_string(), 0.25);

    ThemeManifest {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        id: "obsidian-slate".to_string(),
        name: "Obsidian Slate".to_string(),
        author: "FormaDeck Team".to_string(),
        version: "1.0.0".to_string(),
        capability_tier: CapabilityTier::L1Theme,
        appearance: AppearanceMode::Dark,
        tokens: ThemeTokens {
            background: "#0b0f14".into(),
            surface: "#121821".into(),
            surface_elevated: "#1a222e".into(),
            foreground: "#e6edf3".into(),
            muted_foreground: "#8b949e".into(),
            border: "#263041".into(),
            accent: "#58a6ff".into(),
            accent_foreground: "#0b0f14".into(),
            success: "#3fb950".into(),
            warning: "#d29922".into(),
            danger: "#f85149".into(),
            info: "#58a6ff".into(),
            selection: "#1f6feb44".into(),
            cursor: "#58a6ff".into(),
            ansi: [
                "#0b0f14".into(),
                "#f85149".into(),
                "#3fb950".into(),
                "#d29922".into(),
                "#58a6ff".into(),
                "#bc8cff".into(),
                "#39c5cf".into(),
                "#b1bac4".into(),
                "#6e7681".into(),
                "#ff7b72".into(),
                "#56d364".into(),
                "#e3b341".into(),
                "#79c0ff".into(),
                "#d2a8ff".into(),
                "#56d4dd".into(),
                "#f0f6fc".into(),
            ],
        },
        typography: ThemeTypography {
            ui_family: "Inter".into(),
            mono_family: "JetBrains Mono".into(),
            ui_size_px: 13.0,
            mono_size_px: 13.0,
            line_height: 1.5,
            ligatures: true,
        },
        shaders: vec![ShaderPass {
            name: "subtle-grain".into(),
            kind: ShaderKind::Grain,
            enabled: true,
            entry_path: "shaders/grain.wgsl".into(),
            uniforms,
        }],
        wallpaper: WallpaperConfig {
            kind: WallpaperKind::Gradient,
            source: "linear-gradient(135deg, #0b0f14, #16202e)".into(),
            opacity: 0.9,
            blur_px: 0.0,
            fit: WallpaperFit::Cover,
        },
        ergonomics: ThemeErgonomics {
            editor: EditorErgonomics {
                tab_width: 4,
                cursor_style: EditorCursorStyle::Line,
                minimap: false,
                wrap_lines: false,
                padding_px: 12,
            },
            terminal: TerminalErgonomics {
                cursor_blink: true,
                cursor_style: TerminalCursorStyle::Bar,
                opacity: 0.96,
                padding_x_px: 10,
                padding_y_px: 8,
                scrollback_lines: 20_000,
            },
            chat: ChatErgonomics {
                density: ChatDensity::Comfortable,
                bubble_style: ChatBubbleStyle::Bordered,
                show_avatars: true,
                code_block_theme: "obsidian-slate".into(),
            },
        },
        companion: CompanionConfig {
            avatar_id: Some("petdex-nova".into()),
            anchor: CompanionAnchor::BottomRight,
            scale: 1.0,
            opacity: 0.95,
            click_through: false,
            react_to_events: true,
            muted: false,
        },
    }
}

fn base_avatar(id: &str, name: &str, format: AvatarFormat) -> AvatarManifest {
    AvatarManifest {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        id: id.into(),
        name: name.into(),
        author: "FormaDeck Team".into(),
        version: "1.0.0".into(),
        license: "Apache-2.0".into(),
        format,
        states: vec![
            AvatarState::Idle,
            AvatarState::Thinking,
            AvatarState::Working,
            AvatarState::Success,
            AvatarState::Error,
            AvatarState::WaitingApproval,
        ],
        hit_box: HitBox {
            width: 128,
            height: 128,
            anchor_x: 0.5,
            anchor_y: 1.0,
        },
        integrity: AssetIntegrity {
            sha256: sha256_hex(id.as_bytes()),
            signature_ed25519: None,
        },
    }
}

/// Build a valid Petdex `sprite_sheet_8x9` avatar fixture.
pub fn sample_avatar_sprite_sheet() -> AvatarManifest {
    base_avatar(
        "petdex-nova",
        "Nova (Petdex 8x9)",
        AvatarFormat::SpriteSheet8x9 {
            sheet_path: "avatars/nova/sheet.png".into(),
            columns: 8,
            rows: 9,
            frame_width: 64,
            frame_height: 64,
            fps: 12,
        },
    )
}

/// Build fixtures covering all 6 Avatar Model Hub formats.
pub fn sample_avatar_all_formats() -> Vec<AvatarManifest> {
    vec![
        sample_avatar_sprite_sheet(),
        base_avatar(
            "clawd-slate",
            "Clawd Slate",
            AvatarFormat::ClawdTheme {
                manifest_path: "avatars/clawd/theme.json".into(),
                palette_variant: "midnight".into(),
            },
        ),
        base_avatar(
            "animated-spark",
            "Animated Spark (WebP)",
            AvatarFormat::AnimatedFrames {
                container: AnimatedContainer::Webp,
                asset_path: "avatars/spark/idle.webp".into(),
                fps: 24,
                loop_mode: LoopMode::Loop,
            },
        ),
        base_avatar(
            "lottie-pulse",
            "Lottie Pulse",
            AvatarFormat::VectorLottie {
                lottie_path: "avatars/pulse/anim.json".into(),
                renderer_hint: LottieRendererHint::Canvas,
            },
        ),
        base_avatar(
            "vrm-atlas",
            "Atlas 3D (VRM)",
            AvatarFormat::Vrm3d {
                vrm_path: "avatars/atlas/model.vrm".into(),
                spec_version: VrmSpecVersion::V1_0,
                spring_bones: true,
            },
        ),
        base_avatar(
            "live2d-echo",
            "Echo (Live2D)",
            AvatarFormat::Live2d {
                model_json_path: "avatars/echo/echo.model3.json".into(),
                cubism_version: 4,
                physics_enabled: true,
            },
        ),
    ]
}

/// Build a valid `L3_SHIM` workflow manifest containing modes, rules, and an opt-in shim.
pub fn sample_workflow() -> WorkflowManifest {
    WorkflowManifest {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        id: "focus-build-loop".into(),
        name: "Focus Build Loop".into(),
        description: "Switches companion state on agent/build events and defines an opt-in test shim.".into(),
        version: "1.0.0".into(),
        capability_tier: CapabilityTier::L3Shim,
        modes: vec![WorkspaceMode {
            id: "deep-work".into(),
            label: "Deep Work".into(),
            theme_id: Some("obsidian-slate".into()),
            avatar_id: Some("petdex-nova".into()),
            enter_actions: vec![WorkflowAction::SetAvatarState {
                state: AvatarState::Working,
            }],
            exit_actions: vec![WorkflowAction::SetAvatarState {
                state: AvatarState::Idle,
            }],
        }],
        rules: vec![WorkflowRule {
            id: "on-build-error".into(),
            on: EventMatcher {
                event_kind: "build.failed".into(),
                source: Some("cargo".into()),
                severity_min: Some(EventSeverity::Error),
            },
            when: None,
            actions: vec![
                WorkflowAction::SetAvatarState {
                    state: AvatarState::Error,
                },
                WorkflowAction::Notify {
                    title: "Build Failed".into(),
                    message: "Inspect diagnostics in terminal.".into(),
                },
            ],
            cooldown_ms: 2_000,
            requires_tier: CapabilityTier::L2Workflow,
        }],
        shims: vec![ShimCommand {
            id: "run-tests".into(),
            command: "cargo".into(),
            args: vec!["test".into(), "--workspace".into()],
            working_dir: None,
            env_allowlist: vec!["PATH".into(), "RUST_LOG".into()],
            timeout_ms: 120_000,
            opt_in_required: true,
            risk_level: RiskLevel::Medium,
            sandbox_profile: "workspace-readonly-net-off".into(),
        }],
    }
}

/// Build an Ed25519-signed HOOTL enterprise [`OrgPolicy`] and return `(policy, secret_key)`.
pub fn sample_signed_org_policy() -> (OrgPolicy, [u8; 32]) {
    let (sk, _pk) = generate_ed25519_keypair();
    let mut policy = OrgPolicy {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        policy_id: "acme-hootl-2026".into(),
        org_id: "acme-corp".into(),
        version: 1,
        issued_at: "2026-12-25T16:00:00Z".into(),
        expires_at: Some("2027-12-25T16:00:00Z".into()),
        autonomy_ceiling: AutonomyCeiling {
            max_capability_tier: CapabilityTier::L3Shim,
            hootl_mode: HootlMode::ApproveL3,
            allowed_targets: vec!["terminal".into(), "editor".into(), "agent".into()],
            denied_targets: vec!["production-ssh".into()],
            allowed_registries: vec!["https://registry.formadeck.dev".into()],
            require_signed_packages: true,
            allow_unsigned_local_dev: false,
        },
        rules: vec![PolicyRule {
            id: "escalate-l3".into(),
            effect: PolicyEffect::Escalate,
            capability_tier: CapabilityTier::L3Shim,
            action_pattern: "shim:*".into(),
            reason: "All L3 shims require HOOTL approval.".into(),
        }],
        escalation_channels: vec![EscalationChannel {
            id: "local-ui".into(),
            kind: EscalationChannelKind::LocalPrompt,
            target: "formadeck-studio".into(),
            severity_min: EventSeverity::Warn,
            timeout_secs: 300,
            fallback_effect: PolicyEffect::Deny,
        }],
        audit: AuditPolicyConfig {
            required: true,
            retention_days: 365,
            hash_algorithm: "sha256".into(),
            remote_sink_url: None,
        },
        signature: PolicySignature {
            key_id: "placeholder".into(),
            algorithm: "ed25519".into(),
            public_key_hex: "0".repeat(64),
            signature_hex: "0".repeat(128),
            signed_payload_sha256: "0".repeat(64),
        },
    };
    policy
        .sign_with_key("acme-root-2026", &sk)
        .expect("fixture policy signing must succeed");
    (policy, sk)
}

/// Build a static [`RegistryIndex`] containing a signed package along with its raw bytes.
pub fn sample_registry_index() -> (RegistryIndex, Vec<u8>) {
    let (sk, pk) = generate_ed25519_keypair();
    let payload = serde_json::to_vec(&sample_theme()).expect("serialize theme payload");
    let pkg = RegistryPackage {
        id: "obsidian-slate".into(),
        name: "Obsidian Slate".into(),
        version: "1.0.0".into(),
        kind: PackageKind::Theme,
        description: "Default dark L1 theme for FormaDeck.".into(),
        author: "FormaDeck Team".into(),
        license: "Apache-2.0".into(),
        homepage: Some("https://github.com/ajiteshbankulaa/FormaDeck".into()),
        capability_tier: CapabilityTier::L1Theme,
        marketplace_tier: MarketplaceTier::VerifiedOss,
        download_url: "https://registry.formadeck.dev/packages/obsidian-slate-1.0.0.json".into(),
        size_bytes: payload.len() as u64,
        sha256: sha256_hex(&payload),
        signature_ed25519: sign_ed25519(&sk, &payload),
        key_id: "formadeck-official-2026".into(),
        min_app_version: "0.1.0".into(),
        tags: vec!["dark".into(), "official".into(), "l1".into()],
    };
    let index = RegistryIndex {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        registry_id: "formadeck-official".into(),
        name: "FormaDeck Official Registry".into(),
        base_url: "https://registry.formadeck.dev".into(),
        updated_at: "2026-12-25T16:00:00Z".into(),
        signing_keys: vec![RegistrySigningKey {
            key_id: "formadeck-official-2026".into(),
            public_key_hex: hex_encode(&pk),
            revoked: false,
        }],
        packages: vec![pkg],
    };
    (index, payload)
}

/// Build a valid 2-entry hash-chained audit ledger.
pub fn sample_audit_chain() -> Vec<AuditEntry> {
    let mut e0 = AuditEntry {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        seq: 0,
        timestamp_rfc3339: "2026-12-25T16:00:00Z".into(),
        actor: AuditActor {
            kind: AuditActorKind::User,
            id: "dev@local".into(),
            session_id: Some("sess-01".into()),
        },
        action: "theme.apply".into(),
        target: "terminal:default".into(),
        capability_tier: CapabilityTier::L1Theme,
        decision: AuditDecision::Allow,
        policy_id: Some("oss-default".into()),
        reason: "L1 theme allowed".into(),
        metadata: Map::new(),
        prev_hash: GENESIS_HASH.to_string(),
        entry_hash: String::new(),
        signature_ed25519: None,
    };
    e0.finalize(0, GENESIS_HASH).expect("finalize entry 0");

    let mut e1 = AuditEntry {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        seq: 1,
        timestamp_rfc3339: "2026-12-25T16:01:00Z".into(),
        actor: AuditActor {
            kind: AuditActorKind::Agent,
            id: "claude-code".into(),
            session_id: Some("sess-01".into()),
        },
        action: "shim.invoke:run-tests".into(),
        target: "workspace".into(),
        capability_tier: CapabilityTier::L3Shim,
        decision: AuditDecision::Escalated,
        policy_id: Some("acme-hootl-2026".into()),
        reason: "Requires HOOTL approval".into(),
        metadata: Map::new(),
        prev_hash: e0.entry_hash.clone(),
        entry_hash: String::new(),
        signature_ed25519: None,
    };
    e1.finalize(1, e0.entry_hash.clone())
        .expect("finalize entry 1");

    vec![e0, e1]
}

/// Build a sample workspace [`Event`].
pub fn sample_event() -> Event {
    Event {
        id: "evt-001".into(),
        kind: "build.failed".into(),
        source: "cargo".into(),
        severity: EventSeverity::Error,
        timestamp_rfc3339: "2026-12-25T16:02:00Z".into(),
        payload: json!({ "exit_code": 101, "crate": "uiflow-app" }),
    }
}
