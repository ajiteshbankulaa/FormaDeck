mod support;

use std::fs;
use std::path::Path;

use serde_json::Value;
use support::schema::{load_schema, validate_instance};
use uiflow_assets::avatars::{verify_avatar_integrity, AvatarCatalog};
use uiflow_assets::importers::clawd::import_clawd_theme_with_id;
use uiflow_assets::importers::media::{validate_media_auto, MediaKind};
use uiflow_assets::importers::shader::validate_shader_file;
use uiflow_assets::pack::{
    bundled_packs_dir, load_starter_packs, StarterPack, PACK_AVATAR_FILE, PACK_THEME_FILE,
    PACK_WORKFLOW_FILE,
};
use uiflow_assets::themes::ThemeCatalog;
use uiflow_assets::AssetsError;
use uiflow_core::{AvatarState, CapabilityTier, ShaderKind};

const EXPECTED_PACKS: [&str; 5] = [
    "anime-sakura",
    "cozy-matcha-lofi",
    "cyberdeck-kuro",
    "minimal-ink",
    "retro-amber-crt",
];

#[test]
fn bundled_packs_load_validate_and_stay_small() {
    let packs = StarterPack::load_bundled().expect("bundled starter packs must load");
    let ids: Vec<&str> = packs.iter().map(|pack| pack.id.as_str()).collect();
    assert_eq!(ids, EXPECTED_PACKS);

    for pack in &packs {
        pack.verify_assets().expect("pack assets must verify");
        assert_eq!(pack.workflow.capability_tier, CapabilityTier::L2Workflow);
        assert!(pack.workflow.shims.is_empty());
        assert_eq!(pack.theme.companion.avatar_id.as_deref(), Some(pack.id.as_str()));
        assert!(pack.theme_path().is_file());
        assert!(pack.workflow_path().is_file());
        assert!(pack.avatar_path().is_file());
        assert!(pack.root.starts_with(bundled_packs_dir()));
    }
    assert_eq!(load_starter_packs(&bundled_packs_dir()).unwrap().len(), 5);
}

#[test]
fn bundled_packs_are_schema_valid() {
    let theme_schema = load_schema("theme.v1.json");
    let workflow_schema = load_schema("workflow.v1.json");
    let avatar_schema = load_schema("avatar.v1.json");
    let root = bundled_packs_dir();

    for id in EXPECTED_PACKS {
        let dir = root.join(id);
        for (file, schema) in [
            (PACK_THEME_FILE, &theme_schema),
            (PACK_WORKFLOW_FILE, &workflow_schema),
            (PACK_AVATAR_FILE, &avatar_schema),
        ] {
            let raw = fs::read_to_string(dir.join(file)).expect("manifest file must exist");
            let instance: Value = serde_json::from_str(&raw).expect("manifest must be JSON");
            validate_instance(&instance, schema).unwrap_or_else(|err| {
                panic!("pack '{id}' file '{file}' failed schema validation: {err}")
            });
        }
    }
}

#[test]
fn catalogs_load_the_bundled_packs() {
    let themes = ThemeCatalog::bundled().expect("theme catalog");
    assert_eq!(themes.len(), 5);
    for id in EXPECTED_PACKS {
        assert!(themes.get(id).is_some(), "missing theme '{id}'");
    }

    let avatars = AvatarCatalog::bundled().expect("avatar catalog");
    assert_eq!(avatars.len(), 5);
    for id in EXPECTED_PACKS {
        assert!(avatars.get(id).is_some(), "missing avatar '{id}'");
    }

    let mut themes = ThemeCatalog::new();
    let mut sample = uiflow_core::testing::sample_theme();
    themes.register(sample.clone()).expect("first register");
    assert!(matches!(
        themes.register(sample.clone()),
        Err(AssetsError::Duplicate(_))
    ));
    sample.id = "another-theme".to_string();
    sample.tokens.background = "red".to_string();
    assert!(matches!(
        themes.register(sample),
        Err(AssetsError::InvalidManifest(_))
    ));

    let mut avatars = AvatarCatalog::new();
    let avatar = uiflow_core::testing::sample_avatar_sprite_sheet();
    avatars.register(avatar.clone()).expect("first avatar");
    assert!(matches!(
        avatars.register(avatar),
        Err(AssetsError::Duplicate(_))
    ));
}

#[test]
fn clawd_pack_matches_importer_output() {
    let pack_dir = bundled_packs_dir().join("cozy-matcha-lofi");
    let pack = StarterPack::load_dir(&pack_dir).expect("clawd pack loads");
    let model = import_clawd_theme_with_id(&pack_dir.join("avatars/matcha"), "cozy-matcha-lofi")
        .expect("clawd importer must reproduce the pack avatar");

    // The importer reports `theme.json` relative to the theme directory; the pack manifest
    // reports the same file relative to the pack root. Every other field must match exactly.
    let mut expected = model.manifest.clone();
    expected.format = pack.avatar.format.clone();
    assert_eq!(expected, pack.avatar);
    assert_eq!(model.manifest.format, uiflow_core::AvatarFormat::ClawdTheme {
        manifest_path: "theme.json".to_string(),
        palette_variant: "default".to_string(),
    });
    assert_eq!(model.source, uiflow_assets::AvatarSource::ClawdTheme);
    assert!(model.atlas.is_none());
    assert_eq!(model.assets.len(), 5);
    let sound_names: Vec<&str> = model.sounds.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(sound_names, vec!["complete", "confirm"]);
    assert_eq!(
        model.clip_for_state(AvatarState::Idle).map(|c| c.id.as_str()),
        Some("idle")
    );
    assert_eq!(
        model.clip_for_state(AvatarState::Error).map(|c| c.id.as_str()),
        Some("attention")
    );
    assert_eq!(
        model
            .clip_for_state(AvatarState::WaitingApproval)
            .map(|c| c.id.as_str()),
        Some("attention")
    );
    assert_eq!(
        model
            .clip_for_state(AvatarState::Sleeping)
            .map(|c| c.id.as_str()),
        Some("sleeping")
    );
    assert!(model.clip_for_state(AvatarState::Warning).is_none());
}

#[test]
fn avatar_integrity_and_format_specific_assets_are_checked() {
    let root = bundled_packs_dir();
    let pack = StarterPack::load_dir(&root.join("anime-sakura")).unwrap();
    let mut tampered = pack.avatar.clone();
    tampered.integrity.sha256 = "0".repeat(64);
    let err = verify_avatar_integrity(&tampered, &pack.root).unwrap_err();
    assert!(matches!(err, AssetsError::DigestMismatch { .. }));

    let ink = StarterPack::load_dir(&root.join("minimal-ink")).unwrap();
    let lottie = fs::read(ink.root.join("avatars/ink/pulse.json")).unwrap();
    let info = validate_media_auto(&lottie, "pulse.json", &Default::default()).unwrap();
    assert_eq!(info.kind, MediaKind::LottieJson);
    assert_eq!((info.width, info.height), (Some(128), Some(128)));

    let retro = StarterPack::load_dir(&root.join("retro-amber-crt")).unwrap();
    let apng = fs::read(retro.root.join("avatars/crt/idle.apng")).unwrap();
    let info = validate_media_auto(&apng, "idle.apng", &Default::default()).unwrap();
    assert_eq!(info.kind, MediaKind::Apng);
    assert!(info.animated);
    assert_eq!((info.width, info.height), (Some(96), Some(64)));

    assert_eq!(retro.theme.shaders.len(), 1);
    assert_eq!(retro.theme.shaders[0].kind, ShaderKind::CustomGlsl);
    let language = validate_shader_file(&retro.root.join("shaders/scanlines.frag")).unwrap();
    assert_eq!(language, uiflow_assets::ShaderLanguage::Glsl);
}

fn copy_pack(name: &str, label: &str) -> std::path::PathBuf {
    let dest = support::temp_dir(label).join(name);
    support::copy_dir_all(&bundled_packs_dir().join(name), &dest);
    dest
}

#[test]
fn pack_loader_rejects_tampered_and_unsafe_packs() {
    // Mismatched ids across manifests.
    let dir = copy_pack("anime-sakura", "id-mismatch");
    let wf_path = dir.join(PACK_WORKFLOW_FILE);
    let mut wf: Value = serde_json::from_str(&fs::read_to_string(&wf_path).unwrap()).unwrap();
    wf["id"] = Value::String("other-pack".to_string());
    fs::write(&wf_path, serde_json::to_vec_pretty(&wf).unwrap()).unwrap();
    assert!(matches!(
        StarterPack::load_dir(&dir),
        Err(AssetsError::InvalidManifest(_))
    ));

    // L3 shims are forbidden in curated starter packs.
    let dir = copy_pack("anime-sakura", "l3-shim");
    let wf_path = dir.join(PACK_WORKFLOW_FILE);
    let mut wf: Value = serde_json::from_str(&fs::read_to_string(&wf_path).unwrap()).unwrap();
    wf["capability_tier"] = Value::String("L3_SHIM".to_string());
    fs::write(&wf_path, serde_json::to_vec_pretty(&wf).unwrap()).unwrap();
    assert!(matches!(
        StarterPack::load_dir(&dir),
        Err(AssetsError::InvalidManifest(_))
    ));

    // Executable files are never allowed inside a pack.
    let dir = copy_pack("anime-sakura", "forbidden-ext");
    fs::write(dir.join("install.sh"), b"#!/bin/sh\necho hi\n").unwrap();
    assert!(matches!(
        StarterPack::load_dir(&dir),
        Err(AssetsError::ForbiddenFile { .. })
    ));

    // Extensionless executable binaries and shebang scripts are rejected by content.
    let dir = copy_pack("anime-sakura", "forbidden-magic");
    fs::create_dir_all(dir.join("helpers")).unwrap();
    fs::write(dir.join("helpers/native"), b"\x7fELF\x02\x01\x01\x00").unwrap();
    assert!(matches!(
        StarterPack::load_dir(&dir),
        Err(AssetsError::ForbiddenFile { .. })
    ));
    let dir = copy_pack("anime-sakura", "forbidden-shebang");
    fs::write(dir.join("helpers"), b"#!/bin/sh\necho hi\n").unwrap();
    assert!(matches!(
        StarterPack::load_dir(&dir),
        Err(AssetsError::ForbiddenFile { .. })
    ));

    // Tampered avatar bytes no longer match integrity.sha256.
    let dir = copy_pack("anime-sakura", "tampered-sheet");
    let sheet_path = dir.join("avatars/sakura/spritesheet.png");
    let mut sheet = fs::read(&sheet_path).unwrap();
    sheet.push(0);
    fs::write(&sheet_path, sheet).unwrap();
    assert!(StarterPack::load_dir(&dir).is_err());

    // Wrong cross-reference (theme companion avatar).
    let dir = copy_pack("minimal-ink", "bad-companion");
    let theme_path = dir.join(PACK_THEME_FILE);
    let mut theme: Value = serde_json::from_str(&fs::read_to_string(&theme_path).unwrap()).unwrap();
    theme["companion"]["avatar_id"] = Value::String("missing-avatar".to_string());
    fs::write(&theme_path, serde_json::to_vec_pretty(&theme).unwrap()).unwrap();
    assert!(matches!(
        StarterPack::load_dir(&dir),
        Err(AssetsError::InvalidManifest(_))
    ));

    // Shader with a forbidden #include directive.
    let dir = copy_pack("retro-amber-crt", "bad-shader");
    fs::write(
        dir.join("shaders/scanlines.frag"),
        "#version 330 core\n#include \"evil.glsl\"\nvoid main() {}\n",
    )
    .unwrap();
    assert!(matches!(
        StarterPack::load_dir(&dir),
        Err(AssetsError::ShaderRejected { .. })
    ));

    // Missing avatar asset.
    let dir = copy_pack("minimal-ink", "missing-asset");
    fs::remove_file(dir.join("avatars/ink/pulse.json")).unwrap();
    assert!(StarterPack::load_dir(&dir).is_err());

    // Nonexistent pack directory.
    assert!(StarterPack::load_dir(Path::new("does/not/exist")).is_err());
}

fn rewrite_json(path: &Path, mutate: impl FnOnce(&mut Value)) {
    let mut value: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    mutate(&mut value);
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}

#[test]
fn pack_loader_validates_wallpaper_images_vrm_and_live2d_avatars() {
    let sha = |bytes: &[u8]| uiflow_core::sha256_hex(bytes);

    // Image wallpaper: valid PNG passes, garbage or traversal fails.
    let dir = copy_pack("minimal-ink", "wallpaper-image-ok");
    let wallpaper = support::make_png(64, 64);
    fs::write(dir.join("wallpaper.png"), &wallpaper).unwrap();
    rewrite_json(&dir.join(PACK_THEME_FILE), |theme| {
        theme["wallpaper"] = serde_json::json!({
            "kind": "image",
            "source": "wallpaper.png",
            "opacity": 0.8,
            "blur_px": 0.0,
            "fit": "cover"
        });
    });
    let pack = StarterPack::load_dir(&dir).expect("image wallpaper pack");
    assert_eq!(pack.theme.wallpaper.kind, uiflow_core::WallpaperKind::Image);
    assert_eq!(pack.theme.wallpaper.source, "wallpaper.png");

    let bad = copy_pack("minimal-ink", "wallpaper-image-bad");
    fs::write(bad.join("wallpaper.png"), b"not an image at all").unwrap();
    rewrite_json(&bad.join(PACK_THEME_FILE), |theme| {
        theme["wallpaper"] = serde_json::json!({
            "kind": "image",
            "source": "wallpaper.png",
            "opacity": 1.0,
            "blur_px": 0.0,
            "fit": "cover"
        });
    });
    assert!(matches!(
        StarterPack::load_dir(&bad),
        Err(AssetsError::InvalidMedia { .. })
    ));

    let traversal = copy_pack("minimal-ink", "wallpaper-traversal");
    rewrite_json(&traversal.join(PACK_THEME_FILE), |theme| {
        theme["wallpaper"] = serde_json::json!({
            "kind": "image",
            "source": "../outside.png",
            "opacity": 1.0,
            "blur_px": 0.0,
            "fit": "cover"
        });
    });
    assert!(StarterPack::load_dir(&traversal).is_err());

    // VRM 3D avatar: a GLB with the VRMC_vrm extension passes, a truncated GLB fails.
    let vrm_bytes = support::make_glb(&serde_json::json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_vrm"],
        "extensions": { "VRMC_vrm": { "specVersion": "1.0" } }
    }));
    let dir = copy_pack("minimal-ink", "vrm-ok");
    support::write_file(&dir.join("avatars/ink/pulse.vrm"), &vrm_bytes);
    rewrite_json(&dir.join(PACK_AVATAR_FILE), |avatar| {
        avatar["format"] = serde_json::json!({
            "type": "vrm_3d",
            "vrm_path": "avatars/ink/pulse.vrm",
            "spec_version": "1.0",
            "spring_bones": true
        });
        avatar["integrity"]["sha256"] = Value::String(sha(&vrm_bytes));
    });
    let pack = StarterPack::load_dir(&dir).expect("vrm pack");
    assert!(matches!(pack.avatar.format, uiflow_core::AvatarFormat::Vrm3d { .. }));
    assert!(avatar_schema_ok(&dir));

    let bad_vrm = copy_pack("minimal-ink", "vrm-bad");
    let mut truncated = vrm_bytes.clone();
    truncated.truncate(vrm_bytes.len() - 6);
    support::write_file(&bad_vrm.join("avatars/ink/pulse.vrm"), &truncated);
    rewrite_json(&bad_vrm.join(PACK_AVATAR_FILE), |avatar| {
        avatar["format"] = serde_json::json!({
            "type": "vrm_3d",
            "vrm_path": "avatars/ink/pulse.vrm",
            "spec_version": "1.0",
            "spring_bones": false
        });
        avatar["integrity"]["sha256"] = Value::String(sha(&truncated));
    });
    assert!(matches!(
        StarterPack::load_dir(&bad_vrm),
        Err(AssetsError::InvalidMedia { .. })
    ));

    // Live2D avatar: a JSON object model passes, a non-object or invalid JSON fails.
    let model_json = br#"{"Version":3,"FileReferences":{"Moc":"echo.moc3"}}"#.to_vec();
    let dir = copy_pack("minimal-ink", "live2d-ok");
    support::write_file(&dir.join("avatars/ink/echo.model3.json"), &model_json);
    rewrite_json(&dir.join(PACK_AVATAR_FILE), |avatar| {
        avatar["format"] = serde_json::json!({
            "type": "live2d",
            "model_json_path": "avatars/ink/echo.model3.json",
            "cubism_version": 4,
            "physics_enabled": true
        });
        avatar["integrity"]["sha256"] = Value::String(sha(&model_json));
    });
    let pack = StarterPack::load_dir(&dir).expect("live2d pack");
    assert!(matches!(pack.avatar.format, uiflow_core::AvatarFormat::Live2d { .. }));

    let bad_live2d = copy_pack("minimal-ink", "live2d-bad");
    let not_object = b"[1, 2, 3]".to_vec();
    support::write_file(&bad_live2d.join("avatars/ink/echo.model3.json"), &not_object);
    rewrite_json(&bad_live2d.join(PACK_AVATAR_FILE), |avatar| {
        avatar["format"] = serde_json::json!({
            "type": "live2d",
            "model_json_path": "avatars/ink/echo.model3.json",
            "cubism_version": 4,
            "physics_enabled": false
        });
        avatar["integrity"]["sha256"] = Value::String(sha(&not_object));
    });
    assert!(matches!(
        StarterPack::load_dir(&bad_live2d),
        Err(AssetsError::InvalidMedia { .. })
    ));
}

fn avatar_schema_ok(dir: &Path) -> bool {
    let raw = fs::read_to_string(dir.join(PACK_AVATAR_FILE)).unwrap();
    let instance: Value = serde_json::from_str(&raw).unwrap();
    validate_instance(&instance, &load_schema("avatar.v1.json")).is_ok()
}
