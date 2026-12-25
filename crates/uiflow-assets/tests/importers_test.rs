mod support;

use std::fs;
use std::path::Path;

use serde_json::{json, Value};
use support::{make_ogg, make_png, make_wav, temp_dir, write_file};
use uiflow_assets::importers::clawd::{import_clawd_theme_with, ClawdImportOptions};
use uiflow_assets::importers::petdex::{import_petdex_dir, import_petdex_files};
use uiflow_assets::importers::tinted::{import_tinted_file, import_tinted_yaml, TintedSystem};
use uiflow_assets::{
    import_clawd_theme_dir, import_clawd_theme_with_id, import_petdex_files_with_limits,
    AvatarModel, AvatarSource, AssetsError, MediaInfo, MediaKind, MediaLimits, PetdexVersion,
};
use uiflow_core::{sha256_hex, AppearanceMode, AvatarState};

fn pet_json(id: &str, version: Option<u32>, spritesheet: &str) -> Vec<u8> {
    let mut obj = json!({
        "id": id,
        "displayName": "Petdex Fixture",
        "author": "Fixture Author",
        "version": "1.2.3",
        "license": "Apache-2.0",
        "spritesheetPath": spritesheet,
    });
    if let Some(version) = version {
        obj["spriteVersionNumber"] = json!(version);
    }
    serde_json::to_vec(&obj).unwrap()
}

fn petdex_png(version: PetdexVersion) -> Vec<u8> {
    make_png(1536, version.sheet_height())
}

#[test]
fn petdex_v1_import_maps_all_rows_and_states() {
    let sheet = petdex_png(PetdexVersion::V1);
    let pet = pet_json("sakura-codex", None, "spritesheet.png");
    let model = import_petdex_files(&pet, "spritesheet.png", &sheet).expect("v1 import");

    assert_eq!(model.source, AvatarSource::PetdexV1);
    assert_eq!(model.manifest.id, "sakura-codex");
    assert_eq!(model.manifest.name, "Petdex Fixture");
    assert_eq!(model.manifest.author, "Fixture Author");
    assert_eq!(model.manifest.version, "1.2.3");
    assert_eq!(model.manifest.license, "Apache-2.0");
    assert_eq!(model.manifest.integrity.sha256, sha256_hex(&sheet));
    assert!(model.manifest.integrity.signature_ed25519.is_none());
    assert_eq!(
        model.manifest.states,
        vec![
            AvatarState::Idle,
            AvatarState::Thinking,
            AvatarState::Working,
            AvatarState::Success,
            AvatarState::Warning,
            AvatarState::Error,
            AvatarState::WaitingApproval,
            AvatarState::Sleeping,
        ]
    );

    match &model.manifest.format {
        uiflow_core::AvatarFormat::SpriteSheet8x9 {
            sheet_path,
            columns,
            rows,
            frame_width,
            frame_height,
            fps,
        } => {
            assert_eq!(sheet_path, "spritesheet.png");
            assert_eq!((*columns, *rows), (8, 9));
            assert_eq!((*frame_width, *frame_height), (192, 208));
            assert_eq!(*fps, 8);
        }
        other => panic!("unexpected format {other:?}"),
    }
    assert_eq!(model.manifest.hit_box.width, 192);
    assert_eq!(model.manifest.hit_box.height, 208);
    assert_eq!(model.manifest.hit_box.anchor_x, 0.5);
    assert_eq!(model.manifest.hit_box.anchor_y, 1.0);

    let atlas = model.atlas.as_ref().expect("atlas");
    assert_eq!((atlas.columns, atlas.rows), (8, 9));
    assert_eq!((atlas.frame_width, atlas.frame_height), (192, 208));
    assert!(atlas.look_directions.is_empty());

    let clip_ids: Vec<&str> = model.clips.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        clip_ids,
        vec![
            "idle",
            "running-right",
            "running-left",
            "waving",
            "jumping",
            "failed",
            "waiting",
            "running",
            "review",
        ]
    );
    let idle = model.clip("idle").expect("idle clip");
    assert_eq!(idle.atlas_row, Some(0));
    assert_eq!(idle.columns, vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(idle.frame_durations_ms, vec![280, 110, 110, 140, 140, 320]);
    assert_eq!(model.clip("review").unwrap().atlas_row, Some(8));
    assert_eq!(model.clip("running").unwrap().atlas_row, Some(7));
    assert_eq!(
        model.frame_rect(idle, 1),
        Some(uiflow_assets::FrameRect {
            column: 1,
            row: 0,
            x: 192,
            y: 0,
            width: 192,
            height: 208,
        })
    );
    assert_eq!(
        model.frame_rect(model.clip("review").unwrap(), 2),
        Some(uiflow_assets::FrameRect {
            column: 2,
            row: 8,
            x: 384,
            y: 8 * 208,
            width: 192,
            height: 208,
        })
    );
    assert!(model.frame_rect(idle, 6).is_none());

    for (state, expected) in [
        (AvatarState::Idle, "idle"),
        (AvatarState::Thinking, "review"),
        (AvatarState::Working, "running"),
        (AvatarState::Success, "jumping"),
        (AvatarState::Warning, "failed"),
        (AvatarState::Error, "failed"),
        (AvatarState::WaitingApproval, "waiting"),
        (AvatarState::Sleeping, "waiting"),
    ] {
        assert_eq!(model.clip_for_state(state).map(|c| c.id.as_str()), Some(expected));
    }

    assert_eq!(model.assets.len(), 1);
    let asset = &model.assets[0];
    assert_eq!(asset.path, "spritesheet.png");
    assert_eq!(asset.media_kind, MediaKind::Png);
    assert_eq!((asset.width, asset.height), (Some(1536), Some(1872)));
    assert_eq!(asset.sha256, sha256_hex(&sheet));
    assert!(model.sounds.is_empty());
}

#[test]
fn petdex_v2_import_carries_look_directions() {
    let sheet = petdex_png(PetdexVersion::V2);
    let pet = pet_json("kuro-codex", Some(2), "runner.webp");
    // A real WebP VP8X header keeps the extension/content check honest.
    let webp_sheet = support::make_webp_vp8x(1536, 2288, false);
    let model = import_petdex_files(&pet, "runner.webp", &webp_sheet).expect("v2 import");

    assert_eq!(model.source, AvatarSource::PetdexV2);
    assert_eq!(model.manifest.id, "kuro-codex");
    // Frozen avatar.v1.json schema keeps rows = 9 on the manifest.
    match &model.manifest.format {
        uiflow_core::AvatarFormat::SpriteSheet8x9 { rows, .. } => assert_eq!(*rows, 9),
        other => panic!("unexpected format {other:?}"),
    }
    let atlas = model.atlas.as_ref().expect("atlas");
    assert_eq!((atlas.columns, atlas.rows), (8, 11));
    assert_eq!(atlas.look_directions.len(), 16);
    for (index, direction) in atlas.look_directions.iter().enumerate() {
        assert_eq!(direction.index, index as u8);
        assert!((direction.angle_deg - index as f32 * 22.5).abs() < f32::EPSILON);
        assert_eq!(direction.column, (index % 8) as u8);
        assert_eq!(direction.row, 9 + (index / 8) as u8);
    }
    assert_eq!(atlas.look_directions[15].column, 7);
    assert_eq!(atlas.look_directions[15].row, 10);
    assert_eq!(model.assets[0].media_kind, MediaKind::Webp);
    assert_eq!((model.assets[0].width, model.assets[0].height), (Some(1536), Some(2288)));
    assert_eq!(model.assets[0].sha256, sha256_hex(&webp_sheet));
    let _ = sheet;
}

#[test]
fn petdex_dir_import_and_explicit_v1_version() {
    let dir = temp_dir("petdex-dir");
    let sheet = petdex_png(PetdexVersion::V1);
    let pet = pet_json("dir-pet", Some(1), "pet/spritesheet.png");
    write_file(&dir.join("pet.json"), &pet);
    write_file(&dir.join("pet/spritesheet.png"), &sheet);
    let model = import_petdex_dir(&dir).expect("dir import");
    assert_eq!(model.source, AvatarSource::PetdexV1);
    assert_eq!(model.manifest.id, "dir-pet");
    assert_eq!(model.assets[0].path, "pet/spritesheet.png");
    let _ = fs::remove_dir_all(&dir);

    // Missing pet.json
    let empty = temp_dir("petdex-empty");
    assert!(matches!(
        import_petdex_dir(&empty),
        Err(AssetsError::NotFound(_))
    ));
    let _ = fs::remove_dir_all(&empty);
}

#[test]
fn petdex_rejects_bad_inputs() {
    let v1 = petdex_png(PetdexVersion::V1);

    // Wrong atlas dimensions for the declared version.
    let pet_v2 = pet_json("bad-dims", Some(2), "spritesheet.png");
    assert!(matches!(
        import_petdex_files(&pet_v2, "spritesheet.png", &v1),
        Err(AssetsError::InvalidMedia { .. })
    ));

    // Unsupported atlas version.
    let pet_v3 = pet_json("bad-version", Some(3), "spritesheet.png");
    assert!(import_petdex_files(&pet_v3, "spritesheet.png", &v1).is_err());

    // Non-slug id.
    let pet_bad_id = pet_json("../escape", None, "spritesheet.png");
    assert!(matches!(
        import_petdex_files(&pet_bad_id, "spritesheet.png", &v1),
        Err(AssetsError::InvalidManifest(_))
    ));

    // Traversal in declared spritesheetPath.
    let pet_traversal = pet_json("traversal-pet", None, "../evil.png");
    assert!(matches!(
        import_petdex_files(&pet_traversal, "../evil.png", &v1),
        Err(AssetsError::UnsafePath(_))
    ));

    // Extension/content mismatch: PNG bytes behind a .webp name.
    let pet_webp = pet_json("mismatch-pet", None, "sheet.webp");
    assert!(matches!(
        import_petdex_files(&pet_webp, "sheet.webp", &v1),
        Err(AssetsError::InvalidMedia { .. })
    ));

    // Disallowed spritesheet extension.
    let pet_gif = pet_json("gif-pet", None, "sheet.gif");
    assert!(import_petdex_files(&pet_gif, "sheet.gif", &v1).is_err());

    // Corrupt PNG payload fails the CRC check.
    let mut corrupt = v1.clone();
    let last = corrupt.len() - 20;
    corrupt[last] ^= 0xFF;
    let pet_ok = pet_json("corrupt-pet", None, "spritesheet.png");
    assert!(matches!(
        import_petdex_files(&pet_ok, "spritesheet.png", &corrupt),
        Err(AssetsError::InvalidMedia { .. })
    ));

    // Invalid JSON.
    assert!(import_petdex_files(b"{not json", "spritesheet.png", &v1).is_err());

    // Hard limits: dimension cap and pack byte budget.
    let limits = MediaLimits {
        max_dimension: 1024,
        ..MediaLimits::default()
    };
    assert!(matches!(
        import_petdex_files_with_limits(&pet_ok, "spritesheet.png", &v1, &limits),
        Err(AssetsError::LimitExceeded(_))
    ));
    let tiny = MediaLimits {
        max_pack_bytes: 1024,
        ..MediaLimits::default()
    };
    assert!(matches!(
        import_petdex_files_with_limits(&pet_ok, "spritesheet.png", &v1, &tiny),
        Err(AssetsError::LimitExceeded(_))
    ));
}

fn clawd_theme_json() -> Value {
    json!({
        "schemaVersion": 1,
        "name": "Fixture Clawd",
        "author": "Fixture Author",
        "version": "2.0.0",
        "license": "MIT",
        "viewBox": { "x": 0, "y": 0, "width": 48, "height": 40 },
        "states": {
            "idle": ["idle.png"],
            "thinking": ["thinking.png"],
            "working": ["working.png", "working-2.png"],
            "sleeping": ["sleeping.png"],
            "attention": ["attention.png"],
            "notification": { "fallbackTo": "attention" },
            "error": { "fallbackTo": "attention" }
        },
        "sounds": { "complete": "complete.wav", "confirm": "confirm.ogg" }
    })
}

fn write_clawd_dir(root: &Path, theme: &Value) {
    write_file(
        &root.join("theme.json"),
        &serde_json::to_vec_pretty(theme).unwrap(),
    );
    for name in [
        "idle.png",
        "thinking.png",
        "working.png",
        "working-2.png",
        "sleeping.png",
        "attention.png",
    ] {
        write_file(&root.join("assets").join(name), &make_png(32, 32));
    }
    write_file(&root.join("sounds/complete.wav"), &make_wav());
    write_file(&root.join("sounds/confirm.ogg"), &make_ogg());
}

#[test]
fn clawd_import_resolves_fallbacks_sounds_and_integrity() {
    let root = temp_dir("clawd-ok/my-clawd-theme");
    let theme = clawd_theme_json();
    write_clawd_dir(&root, &theme);

    let model = import_clawd_theme_dir(&root).expect("clawd import");
    assert_eq!(model.source, AvatarSource::ClawdTheme);
    assert_eq!(model.manifest.id, "my-clawd-theme");
    assert_eq!(model.manifest.name, "Fixture Clawd");
    assert_eq!(model.manifest.author, "Fixture Author");
    assert_eq!(model.manifest.version, "2.0.0");
    assert_eq!(model.manifest.license, "MIT");
    assert_eq!(model.manifest.hit_box.width, 48);
    assert_eq!(model.manifest.hit_box.height, 40);
    assert_eq!(model.manifest.hit_box.anchor_x, 0.5);
    assert_eq!(model.manifest.hit_box.anchor_y, 1.0);
    assert_eq!(
        model.manifest.integrity.sha256,
        sha256_hex(&fs::read(root.join("theme.json")).unwrap())
    );
    match &model.manifest.format {
        uiflow_core::AvatarFormat::ClawdTheme {
            manifest_path,
            palette_variant,
        } => {
            assert_eq!(manifest_path, "theme.json");
            assert_eq!(palette_variant, "default");
        }
        other => panic!("unexpected format {other:?}"),
    }
    // attention, error, idle, notification, sleeping, thinking, working
    assert_eq!(model.manifest.states.len(), 7);
    assert!(model.manifest.states.contains(&AvatarState::Success));
    assert!(!model.manifest.states.contains(&AvatarState::Warning));
    assert!(model.atlas.is_none());

    for (state, expected) in [
        (AvatarState::Idle, "idle"),
        (AvatarState::Thinking, "thinking"),
        (AvatarState::Working, "working"),
        (AvatarState::Success, "attention"),
        (AvatarState::Error, "attention"),
        (AvatarState::WaitingApproval, "attention"),
        (AvatarState::Sleeping, "sleeping"),
    ] {
        let clip = model.clip_for_state(state).expect("state clip");
        assert_eq!(clip.id, expected);
        assert_eq!(clip.fps, 12);
        assert!(model.clip(&clip.id).is_some());
    }
    assert!(model.clip_for_state(AvatarState::Warning).is_none());
    // working has two frames -> second clip id.
    assert!(model.clip("working-2").is_some());
    assert!(model.clip("working").unwrap().asset_path.starts_with("assets/"));

    let sound_names: Vec<&str> = model.sounds.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(sound_names, vec!["complete", "confirm"]);
    assert_eq!(model.sounds[0].media_kind, MediaKind::Wav);
    assert_eq!(model.sounds[1].media_kind, MediaKind::Ogg);
    assert_eq!(model.assets.len(), 6);
    assert!(model.sounds.iter().all(|s| s.asset_path.starts_with("sounds/")));
    let _ = fs::remove_dir_all(root.parent().unwrap());

    // Explicit id and options.
    let root = temp_dir("clawd-options/raw");
    write_clawd_dir(&root, &theme);
    let named = import_clawd_theme_with_id(&root, "custom-clawd").expect("explicit id");
    assert_eq!(named.manifest.id, "custom-clawd");
    let options = ClawdImportOptions {
        avatar_id: Some("options-clawd".to_string()),
        limits: MediaLimits::default(),
    };
    let with_options = import_clawd_theme_with(&root, &options).expect("options import");
    assert_eq!(with_options.manifest.id, "options-clawd");
    let bad_options = ClawdImportOptions {
        avatar_id: Some("Bad Id!".to_string()),
        limits: MediaLimits::default(),
    };
    assert!(matches!(
        import_clawd_theme_with(&root, &bad_options),
        Err(AssetsError::InvalidManifest(_))
    ));
    let _ = fs::remove_dir_all(root.parent().unwrap());
}

fn expect_clawd_error(theme: &Value, mutate: impl FnOnce(&Path)) -> AssetsError {
    let temp = temp_dir("clawd-err");
    let root = temp.join("theme");
    write_clawd_dir(&root, theme);
    mutate(&root);
    let err = import_clawd_theme_with_id(&root, "clawd-err").expect_err("must be rejected");
    let _ = fs::remove_dir_all(&temp);
    err
}

#[test]
fn clawd_rejects_bad_themes_and_unsafe_files() {
    let theme = clawd_theme_json();

    // Missing required state (idle).
    let mut missing_idle = theme.clone();
    missing_idle["states"].as_object_mut().unwrap().remove("idle");
    let err = expect_clawd_error(&missing_idle, |_| {});
    assert!(matches!(err, AssetsError::InvalidManifest(_)), "{err:?}");

    // Missing referenced asset file.
    let err = expect_clawd_error(&theme, |root| {
        fs::remove_file(root.join("assets/idle.png")).unwrap();
    });
    assert!(matches!(err, AssetsError::NotFound(_)), "{err:?}");

    // Traversal in state file.
    let mut traversal = theme.clone();
    traversal["states"]["idle"] = json!(["../outside.png"]);
    let err = expect_clawd_error(&traversal, |_| {});
    assert!(matches!(err, AssetsError::UnsafePath(_)), "{err:?}");

    // Fallback cycle.
    let mut cycle = theme.clone();
    cycle["states"]["notification"] = json!({ "fallbackTo": "error" });
    cycle["states"]["error"] = json!({ "fallbackTo": "notification" });
    let err = expect_clawd_error(&cycle, |_| {});
    assert!(matches!(err, AssetsError::InvalidManifest(_)), "{err:?}");

    // Fallback to an unknown state.
    let mut unknown_fallback = theme.clone();
    unknown_fallback["states"]["notification"] = json!({ "fallbackTo": "does-not-exist" });
    let err = expect_clawd_error(&unknown_fallback, |_| {});
    assert!(matches!(err, AssetsError::InvalidManifest(_)), "{err:?}");

    // Unsupported sound container (.mp3) and non-matching magic bytes.
    let mut mp3 = theme.clone();
    mp3["sounds"] = json!({ "complete": "complete.mp3" });
    let err = expect_clawd_error(&mp3, |root| {
        write_file(&root.join("sounds/complete.mp3"), b"ID3\x04\0\0\0\0\0\0");
    });
    assert!(matches!(err, AssetsError::UnsupportedFormat(_)), "{err:?}");

    // A WAV file name with OGG magic bytes is rejected by the magic-byte check.
    let err = expect_clawd_error(&theme, |root| {
        write_file(&root.join("sounds/complete.wav"), &make_ogg());
    });
    assert!(matches!(err, AssetsError::InvalidMedia { .. }), "{err:?}");

    let err = expect_clawd_error(&theme, |root| {
        write_file(&root.join("sounds/complete.wav"), b"this is not a wav file");
    });
    assert!(matches!(err, AssetsError::InvalidMedia { .. }), "{err:?}");

    // Image with wrong, unaccepted magic bytes.
    let err = expect_clawd_error(&theme, |root| {
        write_file(&root.join("assets/thinking.png"), b"<html>not an image</html>");
    });
    assert!(matches!(err, AssetsError::InvalidMedia { .. }), "{err:?}");

    // Sound path traversal.
    let mut sound_traversal = theme.clone();
    sound_traversal["sounds"] = json!({ "complete": "../theme.json" });
    let err = expect_clawd_error(&sound_traversal, |_| {});
    assert!(matches!(err, AssetsError::UnsafePath(_)), "{err:?}");

    // Unsupported schema version.
    let mut bad_version = theme.clone();
    bad_version["schemaVersion"] = json!(2);
    let err = expect_clawd_error(&bad_version, |_| {});
    assert!(matches!(err, AssetsError::UnsupportedFormat(_)), "{err:?}");

    // SVG with script is rejected.
    let err = expect_clawd_error(&theme, |root| {
        write_file(
            &root.join("assets/attention.png"),
            b"<svg viewBox=\"0 0 10 10\"><script>alert(1)</script></svg>",
        );
    });
    assert!(matches!(err, AssetsError::InvalidMedia { .. }), "{err:?}");

    // Limits: 4096 surface cap.
    let temp = temp_dir("clawd-limits");
    let root = temp.join("theme");
    write_clawd_dir(&root, &theme);
    let options = ClawdImportOptions {
        avatar_id: None,
        limits: MediaLimits {
            max_dimension: 16,
            ..MediaLimits::default()
        },
    };
    let err = import_clawd_theme_with(&root, &options).expect_err("limit must trip");
    assert!(matches!(err, AssetsError::LimitExceeded(_)), "{err:?}");
    let _ = fs::remove_dir_all(&temp);
}

fn base16_yaml(variant: &str, base00: &str) -> String {
    format!(
        "system: \"base16\"\nname: \"Catppuccin Mocha\"\nauthor: \"catppuccin\"\ndescription: \"Soothing pastel theme\"\nvariant: \"{variant}\"\npalette:\n  base00: \"{base00}\"\n  base01: \"#181825\"\n  base02: \"#313244\"\n  base03: \"#45475a\"\n  base04: \"#585b70\"\n  base05: \"#cdd6f4\"\n  base06: \"#f5e0dc\"\n  base07: \"#b4befe\"\n  base08: \"#f38ba8\"\n  base09: \"#fab387\"\n  base0A: \"#f9e2af\"\n  base0B: \"#a6e3a1\"\n  base0C: \"#94e2d5\"\n  base0D: \"#89b4fa\"\n  base0E: \"#cba6f7\"\n  base0F: \"#f2cdcd\"\n"
    )
}

fn base24_yaml() -> &'static str {
    "system: base24\nname: Base24 Test\npalette:\n  base00: \"#000000\"\n  base01: \"#111111\"\n  base02: \"#222222\"\n  base03: \"#333333\"\n  base04: \"#444444\"\n  base05: \"#555555\"\n  base06: \"#666666\"\n  base07: \"#777777\"\n  base08: \"#880000\"\n  base09: \"#990000\"\n  base0A: \"#aa0000\"\n  base0B: \"#bb0000\"\n  base0C: \"#cc0000\"\n  base0D: \"#dd0000\"\n  base0E: \"#ee0000\"\n  base0F: \"#ff0000\"\n  base10: \"#001100\"\n  base11: \"#002200\"\n  base12: \"#003300\"\n  base13: \"#004400\"\n  base14: \"#005500\"\n  base15: \"#006600\"\n  base16: \"#007700\"\n  base17: \"#008800\"\n"
}

#[test]
fn tinted_base16_and_base24_import_to_manifests() {
    let pack = import_tinted_yaml(&base16_yaml("dark", "#1e1e2e")).expect("base16");
    assert_eq!(pack.system, TintedSystem::Base16);
    assert_eq!(pack.id, "catppuccin-mocha");
    assert_eq!(pack.name, "Catppuccin Mocha");
    assert_eq!(pack.author.as_deref(), Some("catppuccin"));
    assert_eq!(pack.description.as_deref(), Some("Soothing pastel theme"));
    assert_eq!(pack.appearance, AppearanceMode::Dark);
    assert_eq!(pack.base_tokens.len(), 16);
    assert_eq!(pack.base_tokens.get("base00").map(String::as_str), Some("#1e1e2e"));
    assert_eq!(pack.tokens.background, "#1e1e2e");
    assert_eq!(pack.tokens.accent, "#89b4fa");
    assert_eq!(pack.tokens.danger, "#f38ba8");
    assert_eq!(pack.tokens.success, "#a6e3a1");
    assert_eq!(pack.tokens.foreground, "#cdd6f4");
    assert_eq!(
        pack.tokens.ansi,
        [
            "#1e1e2e", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#cba6f7", "#94e2d5", "#cdd6f4",
            "#45475a", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#cba6f7", "#94e2d5", "#b4befe",
        ]
    );

    let manifest = pack.to_manifest().expect("to_manifest");
    assert_eq!(manifest.id, "catppuccin-mocha");
    assert_eq!(manifest.tokens, pack.tokens);
    assert_eq!(manifest.appearance, AppearanceMode::Dark);
    assert!(manifest.shaders.is_empty());

    let template = uiflow_core::testing::sample_theme();
    let applied = pack.apply_to_manifest(&template).expect("apply");
    assert_eq!(applied.id, "catppuccin-mocha");
    assert_eq!(applied.tokens.accent, "#89b4fa");
    assert_eq!(applied.companion, template.companion);

    // Explicit id override.
    let forced = pack
        .clone();
    let renamed = uiflow_assets::import_tinted_yaml_with_id(&base16_yaml("dark", "#1e1e2e"), "my-theme")
        .expect("explicit id");
    assert_eq!(renamed.id, "my-theme");
    assert_eq!(renamed.tokens, forced.tokens);

    // Base24 with 24 tokens and derived light appearance (no variant key).
    let base24 = import_tinted_yaml(base24_yaml()).expect("base24");
    assert_eq!(base24.system, TintedSystem::Base24);
    assert_eq!(base24.base_tokens.len(), 24);
    assert_eq!(base24.base_tokens.get("base17").map(String::as_str), Some("#008800"));
    assert_eq!(base24.appearance, AppearanceMode::Dark);
    assert_eq!(base24.id, "base24-test");
    assert_eq!(base24.tokens.info, "#cc0000");
    assert_eq!(base24.tokens.accent, "#dd0000");
    // Base24 bright ANSI slots map to base10..base17 in standard ANSI order.
    assert_eq!(
        base24.tokens.ansi,
        [
            "#000000", "#880000", "#bb0000", "#aa0000", "#dd0000", "#ee0000", "#cc0000", "#555555",
            "#001100", "#002200", "#003300", "#004400", "#005500", "#006600", "#007700", "#008800",
        ]
    );
    base24.to_manifest().expect("base24 manifest");

    // Light variant flag and derived light palette.
    let light = import_tinted_yaml(&base16_yaml("light", "#eff1f5")).expect("light");
    assert_eq!(light.appearance, AppearanceMode::Light);
    let derived = import_tinted_yaml(&base16_yaml("", "#ffffff").replace("variant: \"\"\n", ""))
        .expect("derived appearance");
    assert_eq!(derived.appearance, AppearanceMode::Light);
    assert_eq!(derived.system, TintedSystem::Base16);
    assert_eq!(derived.base_tokens.len(), 16);
}

#[test]
fn tinted_file_import_and_strict_parser_rejections() {
    let dir = temp_dir("tinted");
    let path = dir.join("mocha.yaml");
    fs::write(&path, base16_yaml("dark", "#1e1e2e")).unwrap();
    let pack = import_tinted_file(&path).expect("file import");
    assert_eq!(pack.id, "catppuccin-mocha");
    let _ = fs::remove_dir_all(&dir);

    // Missing palette token.
    let missing = base16_yaml("dark", "#1e1e2e").replace("  base0F: \"#f2cdcd\"\n", "");
    assert!(matches!(
        import_tinted_yaml(&missing),
        Err(AssetsError::InvalidManifest(_))
    ));

    // Invalid color value.
    let bad_color = base16_yaml("dark", "#1e1e2e").replace("base0D: \"#89b4fa\"", "base0D: \"blue\"");
    assert!(matches!(
        import_tinted_yaml(&bad_color),
        Err(AssetsError::InvalidManifest(_))
    ));

    // Tab indentation.
    let tabs = base16_yaml("dark", "#1e1e2e").replace("  base00", "\tbase00");
    assert!(import_tinted_yaml(&tabs).is_err());

    // Unknown top-level key.
    let unknown = format!("{}\n{}", base16_yaml("dark", "#1e1e2e"), "extra: \"nope\"\n");
    assert!(matches!(
        import_tinted_yaml(&unknown),
        Err(AssetsError::InvalidManifest(_))
    ));

    // Unknown palette key.
    let bad_key = base16_yaml("dark", "#1e1e2e").replace("base0F:", "base0G:");
    assert!(matches!(
        import_tinted_yaml(&bad_key),
        Err(AssetsError::InvalidManifest(_))
    ));

    // Unsupported system.
    let bad_system = base16_yaml("dark", "#1e1e2e").replace("base16", "base32");
    assert!(matches!(
        import_tinted_yaml(&bad_system),
        Err(AssetsError::UnsupportedFormat(_))
    ));

    // Missing name.
    let no_name = base16_yaml("dark", "#1e1e2e").replace("name: \"Catppuccin Mocha\"\n", "");
    assert!(matches!(
        import_tinted_yaml(&no_name),
        Err(AssetsError::InvalidManifest(_))
    ));

    // Flow-style collections are rejected by the strict subset parser.
    let flow = base16_yaml("dark", "#1e1e2e").replace(
        "  base00: \"#1e1e2e\"",
        "  base00: { a: \"#1e1e2e\" }",
    );
    assert!(import_tinted_yaml(&flow).is_err());

    // Empty document.
    assert!(import_tinted_yaml("").is_err());
}

#[test]
fn avatar_model_clip_helpers_are_consistent() {
    // Sanity check the shared AvatarModel helpers used by Wave 2 UI code.
    let model: AvatarModel = import_petdex_files(
        &pet_json("helper-pet", None, "spritesheet.png"),
        "spritesheet.png",
        &petdex_png(PetdexVersion::V1),
    )
    .unwrap();
    let clip = model.clip("idle").unwrap();
    let media = MediaInfo {
        kind: MediaKind::Png,
        width: Some(1536),
        height: Some(1872),
        byte_len: 0,
        animated: false,
    };
    assert_eq!(media.kind, MediaKind::Png);
    assert_eq!(clip.fps, 5);
    assert_eq!(clip.duration_ms, None);
}

#[test]
fn clawd_import_builds_tiers_idle_animations_and_reactions() {
    let temp = temp_dir("clawd-extras");
    let root = temp.join("theme");
    let theme = json!({
        "schemaVersion": 1,
        "name": "Extras Clawd",
        "states": {
            "idle": ["idle.png"],
            "thinking": ["thinking.png"],
            "working": ["working.png"],
            "sleeping": { "fallbackTo": "idle" }
        },
        "workingTiers": [
            { "minSessions": 1, "file": "tier-1.png" },
            { "minSessions": 5, "file": "tier-5.png" }
        ],
        "jugglingTiers": [{ "file": "juggle.png" }],
        "idleAnimations": [{ "file": "idle-anim.png", "duration": 1200 }],
        "reactions": {
            "drag": { "file": "drag.png", "fileLeft": "drag-l.png", "fileRight": "drag-r.png", "duration": 800 },
            "clickLeft": { "files": ["click-1.png", "click-2.png"], "duration": 600 },
            "double": { "file": "double.png" }
        }
    });
    write_file(
        &root.join("theme.json"),
        &serde_json::to_vec_pretty(&theme).unwrap(),
    );
    for name in [
        "idle.png",
        "thinking.png",
        "working.png",
        "tier-1.png",
        "tier-5.png",
        "juggle.png",
        "idle-anim.png",
        "drag.png",
        "drag-l.png",
        "drag-r.png",
        "click-1.png",
        "click-2.png",
        "double.png",
    ] {
        write_file(&root.join("assets").join(name), &make_png(24, 24));
    }

    let model = import_clawd_theme_with_id(&root, "extras-clawd").expect("extras import");
    // Sleeping falls back to idle; success/error/notification are absent from states.
    assert_eq!(
        model.clip_for_state(AvatarState::Sleeping).map(|c| c.id.as_str()),
        Some("idle")
    );
    assert!(model.clip_for_state(AvatarState::Success).is_none());
    assert!(!model.manifest.states.contains(&AvatarState::Success));
    assert_eq!(model.manifest.states.len(), 4);

    let ids: Vec<&str> = model.clips.iter().map(|c| c.id.as_str()).collect();
    for expected in [
        "working-tier-1",
        "working-tier-5",
        "juggling-tier-1",
        "idle-animation-1",
        "reaction-drag",
        "reaction-drag-left",
        "reaction-drag-right",
        "reaction-click-left",
        "reaction-click-left-2",
        "reaction-double",
    ] {
        assert!(ids.contains(&expected), "missing extra clip '{expected}' in {ids:?}");
    }
    let tier = model.clip("working-tier-5").unwrap();
    assert_eq!(tier.state, None);
    assert_eq!(tier.loop_mode, uiflow_core::LoopMode::Loop);
    assert_eq!(tier.duration_ms, None);
    assert!(tier.asset_path.ends_with("tier-5.png"));
    let idle_anim = model.clip("idle-animation-1").unwrap();
    assert_eq!(idle_anim.loop_mode, uiflow_core::LoopMode::Once);
    assert_eq!(idle_anim.duration_ms, Some(1200));
    let drag = model.clip("reaction-drag").unwrap();
    assert_eq!(drag.loop_mode, uiflow_core::LoopMode::Once);
    assert_eq!(drag.duration_ms, Some(800));
    let click2 = model.clip("reaction-click-left-2").unwrap();
    assert_eq!(click2.duration_ms, Some(600));
    let double = model.clip("reaction-double").unwrap();
    assert_eq!(double.duration_ms, None);

    assert!(model.sounds.is_empty());
    // 3 state images + 13 extra images + idle fallback is reused (not duplicated).
    let unique: std::collections::HashSet<&str> =
        model.assets.iter().map(|a| a.path.as_str()).collect();
    assert_eq!(unique.len(), 13);
    // Without a viewBox the default 45x45 hit box is used.
    assert_eq!((model.manifest.hit_box.width, model.manifest.hit_box.height), (45, 45));
    let _ = fs::remove_dir_all(&temp);
}
