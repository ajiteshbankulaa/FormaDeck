//! Full JSON-schema-level validation for the frozen v1 manifests plus shared helpers.

use std::collections::HashSet;

use uiflow_core::{
    AvatarFormat, AvatarManifest, ThemeManifest, WorkflowAction, WorkflowManifest, SCHEMA_VERSION_V1,
};

use crate::error::{AssetsError, AssetsResult};

fn invalid(message: impl Into<String>) -> AssetsError {
    AssetsError::InvalidManifest(message.into())
}

/// True when `id` matches `^[a-z0-9][a-z0-9._-]{1,63}$`.
pub fn is_valid_slug(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.len() < 2 || bytes.len() > 64 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

/// Convert free-form text into a schema-valid lowercase slug (2..=64 chars).
pub fn slugify(input: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() && out.len() < 64 {
                out.push('-');
            }
            pending_dash = false;
            if out.len() < 64 {
                out.push(ch.to_ascii_lowercase());
            }
        } else {
            pending_dash = true;
        }
    }
    while out.ends_with('-') || out.ends_with('.') {
        out.pop();
    }
    let mut first_ok = out
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !first_ok {
        out.clear();
        first_ok = false;
    }
    if out.len() < 2 || !first_ok {
        let mut base = slugify_raw(fallback);
        if base.len() < 2 {
            base.push_str("-pack");
        }
        return base;
    }
    out
}

fn slugify_raw(input: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() && out.len() < 64 {
                out.push('-');
            }
            pending_dash = false;
            if out.len() < 64 {
                out.push(ch.to_ascii_lowercase());
            }
        } else {
            pending_dash = true;
        }
    }
    while out.starts_with('-') || out.ends_with('-') {
        if out.starts_with('-') {
            out.remove(0);
        } else {
            out.pop();
        }
    }
    out
}

/// True for `#rrggbb` or `#rrggbbaa` colors.
pub fn is_hex_color(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// True for a lowercase hex digest of exactly `len` characters.
pub fn is_hex_digest(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn check_len(value: &str, min: usize, max: usize, field: &str) -> AssetsResult<()> {
    let count = value.chars().count();
    if count < min || count > max {
        return Err(invalid(format!(
            "{field} length must be in {min}..={max} characters, got {count}"
        )));
    }
    Ok(())
}

/// Validate a [`ThemeManifest`] against every constraint of `schemas/theme.v1.json`.
pub fn validate_theme_manifest(theme: &ThemeManifest) -> AssetsResult<()> {
    theme.validate()?;
    if theme.schema_version != SCHEMA_VERSION_V1 {
        return Err(invalid("theme schema_version must be 1.0.0"));
    }
    if !is_valid_slug(&theme.id) {
        return Err(invalid(format!("theme id '{}' is not a valid slug", theme.id)));
    }
    check_len(&theme.name, 1, 120, "theme.name")?;
    check_len(&theme.author, 1, 120, "theme.author")?;
    check_len(&theme.version, 1, 32, "theme.version")?;

    let tokens = &theme.tokens;
    let named_colors = [
        ("background", &tokens.background),
        ("surface", &tokens.surface),
        ("surface_elevated", &tokens.surface_elevated),
        ("foreground", &tokens.foreground),
        ("muted_foreground", &tokens.muted_foreground),
        ("border", &tokens.border),
        ("accent", &tokens.accent),
        ("accent_foreground", &tokens.accent_foreground),
        ("success", &tokens.success),
        ("warning", &tokens.warning),
        ("danger", &tokens.danger),
        ("info", &tokens.info),
        ("selection", &tokens.selection),
        ("cursor", &tokens.cursor),
    ];
    for (name, value) in named_colors {
        if !is_hex_color(value) {
            return Err(invalid(format!("tokens.{name} '{value}' must be #rrggbb or #rrggbbaa")));
        }
    }
    for (index, value) in tokens.ansi.iter().enumerate() {
        if !is_hex_color(value) {
            return Err(invalid(format!(
                "tokens.ansi[{index}] '{value}' must be #rrggbb or #rrggbbaa"
            )));
        }
    }

    let typography = &theme.typography;
    check_len(&typography.ui_family, 1, 200, "typography.ui_family")?;
    check_len(&typography.mono_family, 1, 200, "typography.mono_family")?;
    if !(8.0..=48.0).contains(&typography.ui_size_px) {
        return Err(invalid("typography.ui_size_px must be in 8..=48"));
    }
    if !(8.0..=48.0).contains(&typography.mono_size_px) {
        return Err(invalid("typography.mono_size_px must be in 8..=48"));
    }
    if !(1.0..=3.0).contains(&typography.line_height) {
        return Err(invalid("typography.line_height must be in 1.0..=3.0"));
    }

    for shader in &theme.shaders {
        if shader.name.trim().is_empty() {
            return Err(invalid("shader.name must be non-empty"));
        }
        if shader.entry_path.trim().is_empty() {
            return Err(invalid(format!("shader '{}' entry_path must be non-empty", shader.name)));
        }
        if !shader.uniforms.values().all(|v| v.is_finite()) {
            return Err(invalid(format!(
                "shader '{}' uniforms must be finite numbers",
                shader.name
            )));
        }
    }

    if !(0.0..=1.0).contains(&theme.wallpaper.opacity) {
        return Err(invalid("wallpaper.opacity must be in 0..=1"));
    }
    if !(0.0..=100.0).contains(&theme.wallpaper.blur_px) {
        return Err(invalid("wallpaper.blur_px must be in 0..=100"));
    }

    let editor = &theme.ergonomics.editor;
    if !(1..=16).contains(&editor.tab_width) {
        return Err(invalid("ergonomics.editor.tab_width must be in 1..=16"));
    }
    if editor.padding_px > 64 {
        return Err(invalid("ergonomics.editor.padding_px must be in 0..=64"));
    }
    let terminal = &theme.ergonomics.terminal;
    if !(0.1..=1.0).contains(&terminal.opacity) {
        return Err(invalid("ergonomics.terminal.opacity must be in 0.1..=1.0"));
    }
    if terminal.padding_x_px > 64 || terminal.padding_y_px > 64 {
        return Err(invalid("ergonomics.terminal padding must be in 0..=64"));
    }
    if !(100..=1_000_000).contains(&terminal.scrollback_lines) {
        return Err(invalid("ergonomics.terminal.scrollback_lines must be in 100..=1000000"));
    }
    if theme.ergonomics.chat.code_block_theme.trim().is_empty() {
        return Err(invalid("ergonomics.chat.code_block_theme must be non-empty"));
    }

    if !(0.25..=4.0).contains(&theme.companion.scale) {
        return Err(invalid("companion.scale must be in 0.25..=4.0"));
    }
    if !(0.0..=1.0).contains(&theme.companion.opacity) {
        return Err(invalid("companion.opacity must be in 0..=1"));
    }
    Ok(())
}

/// Validate an [`AvatarManifest`] against every constraint of `schemas/avatar.v1.json`.
pub fn validate_avatar_manifest(avatar: &AvatarManifest) -> AssetsResult<()> {
    avatar.validate()?;
    if avatar.schema_version != SCHEMA_VERSION_V1 {
        return Err(invalid("avatar schema_version must be 1.0.0"));
    }
    if !is_valid_slug(&avatar.id) {
        return Err(invalid(format!("avatar id '{}' is not a valid slug", avatar.id)));
    }
    check_len(&avatar.name, 1, 120, "avatar.name")?;
    check_len(&avatar.author, 1, 120, "avatar.author")?;
    check_len(&avatar.version, 1, 32, "avatar.version")?;
    check_len(&avatar.license, 1, 64, "avatar.license")?;

    let mut seen_states = HashSet::new();
    for state in &avatar.states {
        if !seen_states.insert(*state) {
            return Err(invalid("avatar.states must not contain duplicates"));
        }
    }

    match &avatar.format {
        AvatarFormat::SpriteSheet8x9 {
            sheet_path,
            columns,
            rows,
            frame_width,
            frame_height,
            fps,
        } => {
            if sheet_path.trim().is_empty() {
                return Err(invalid("sprite_sheet_8x9 sheet_path must be non-empty"));
            }
            if *columns != 8 || *rows != 9 {
                return Err(invalid("sprite_sheet_8x9 requires columns = 8 and rows = 9"));
            }
            if *frame_width == 0 || *frame_height == 0 {
                return Err(invalid("sprite_sheet_8x9 frame dimensions must be >= 1"));
            }
            if !(1..=120).contains(fps) {
                return Err(invalid("sprite_sheet_8x9 fps must be in 1..=120"));
            }
        }
        AvatarFormat::ClawdTheme {
            manifest_path,
            palette_variant,
        } => {
            if manifest_path.trim().is_empty() || palette_variant.trim().is_empty() {
                return Err(invalid(
                    "clawd_theme manifest_path and palette_variant must be non-empty",
                ));
            }
        }
        AvatarFormat::AnimatedFrames {
            asset_path, fps, ..
        } => {
            if asset_path.trim().is_empty() {
                return Err(invalid("animated_frames asset_path must be non-empty"));
            }
            if !(1..=120).contains(fps) {
                return Err(invalid("animated_frames fps must be in 1..=120"));
            }
        }
        AvatarFormat::VectorLottie { lottie_path, .. } => {
            if lottie_path.trim().is_empty() {
                return Err(invalid("vector_lottie lottie_path must be non-empty"));
            }
        }
        AvatarFormat::Vrm3d { vrm_path, .. } => {
            if vrm_path.trim().is_empty() {
                return Err(invalid("vrm_3d vrm_path must be non-empty"));
            }
        }
        AvatarFormat::Live2d {
            model_json_path,
            cubism_version,
            ..
        } => {
            if model_json_path.trim().is_empty() {
                return Err(invalid("live2d model_json_path must be non-empty"));
            }
            if !(3..=5).contains(cubism_version) {
                return Err(invalid("live2d cubism_version must be in 3..=5"));
            }
        }
    }

    if avatar.hit_box.width == 0 || avatar.hit_box.width > 4096 {
        return Err(invalid("hit_box.width must be in 1..=4096"));
    }
    if avatar.hit_box.height == 0 || avatar.hit_box.height > 4096 {
        return Err(invalid("hit_box.height must be in 1..=4096"));
    }
    if !(0.0..=1.0).contains(&avatar.hit_box.anchor_x)
        || !(0.0..=1.0).contains(&avatar.hit_box.anchor_y)
    {
        return Err(invalid("hit_box anchors must be in 0.0..=1.0"));
    }
    if !is_hex_digest(&avatar.integrity.sha256, 64) {
        return Err(invalid(
            "integrity.sha256 must be exactly 64 lowercase hex characters",
        ));
    }
    if let Some(signature) = &avatar.integrity.signature_ed25519 {
        if !is_hex_digest(signature, 128) {
            return Err(invalid(
                "integrity.signature_ed25519 must be exactly 128 lowercase hex characters",
            ));
        }
    }
    Ok(())
}

/// Validate a [`WorkflowManifest`] against every constraint of `schemas/workflow.v1.json`.
pub fn validate_workflow_manifest(workflow: &WorkflowManifest) -> AssetsResult<()> {
    workflow.validate()?;
    if workflow.schema_version != SCHEMA_VERSION_V1 {
        return Err(invalid("workflow schema_version must be 1.0.0"));
    }
    if !is_valid_slug(&workflow.id) {
        return Err(invalid(format!("workflow id '{}' is not a valid slug", workflow.id)));
    }
    check_len(&workflow.name, 1, 120, "workflow.name")?;
    check_len(&workflow.description, 0, 1000, "workflow.description")?;
    check_len(&workflow.version, 1, 32, "workflow.version")?;

    for mode in &workflow.modes {
        if mode.id.trim().is_empty() || mode.label.trim().is_empty() {
            return Err(invalid("workflow mode id and label must be non-empty"));
        }
        for action in mode.enter_actions.iter().chain(mode.exit_actions.iter()) {
            validate_action(action)?;
        }
    }
    for rule in &workflow.rules {
        if rule.id.trim().is_empty() {
            return Err(invalid("workflow rule id must be non-empty"));
        }
        if rule.on.event_kind.trim().is_empty() {
            return Err(invalid(format!("rule '{}' event_kind must be non-empty", rule.id)));
        }
        if rule.cooldown_ms > 86_400_000 {
            return Err(invalid(format!(
                "rule '{}' cooldown_ms must be <= 86400000",
                rule.id
            )));
        }
        for action in &rule.actions {
            validate_action(action)?;
        }
    }
    for shim in &workflow.shims {
        if shim.id.trim().is_empty()
            || shim.command.trim().is_empty()
            || shim.sandbox_profile.trim().is_empty()
        {
            return Err(invalid(format!(
                "shim '{}' must define non-empty id, command, and sandbox_profile",
                shim.id
            )));
        }
        if !(100..=3_600_000).contains(&shim.timeout_ms) {
            return Err(invalid(format!(
                "shim '{}' timeout_ms must be in 100..=3600000",
                shim.id
            )));
        }
        if !shim.opt_in_required {
            return Err(invalid(format!("shim '{}' must require explicit opt-in", shim.id)));
        }
    }
    Ok(())
}

fn validate_action(action: &WorkflowAction) -> AssetsResult<()> {
    let empty = |what: &str| invalid(format!("workflow action {what} must be non-empty"));
    match action {
        WorkflowAction::ApplyTheme { theme_id } if theme_id.trim().is_empty() => {
            Err(empty("apply_theme.theme_id"))
        }
        WorkflowAction::SetAvatarState { .. } => Ok(()),
        WorkflowAction::SwitchMode { mode_id } if mode_id.trim().is_empty() => {
            Err(empty("switch_mode.mode_id"))
        }
        WorkflowAction::Notify { title, message }
            if title.trim().is_empty() || message.trim().is_empty() =>
        {
            Err(empty("notify title/message"))
        }
        WorkflowAction::RunShim { shim_id } if shim_id.trim().is_empty() => {
            Err(empty("run_shim.shim_id"))
        }
        WorkflowAction::Escalate { reason } if reason.trim().is_empty() => {
            Err(empty("escalate.reason"))
        }
        _ => Ok(()),
    }
}
