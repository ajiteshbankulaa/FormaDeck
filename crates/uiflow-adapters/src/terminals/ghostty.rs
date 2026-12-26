//! Ghostty adapter: managed `ghostty.conf`, generated GLSL shader, and an
//! idempotent `config-file = ?...` marker in the user's Ghostty config.

use std::path::{Path, PathBuf};

use uiflow_core::{
    BoxFuture, CoreResult, PatchPlan, ShaderPass, TargetAdapter, TargetKind, ThemeManifest,
};

use super::patchkit::{
    build_replace_patch, build_replace_patch_with_existing, composite_over, env_dirs_from_env,
    format_number, normalize_color, quote_config_value, read_optional, remove_file_if_exists,
    shader_kind_slug, strip_marker_block, upsert_marker_block, EnvDirs, FilePatchSet,
    MarkerPlacement, Platform,
};

/// Adapter id used in `PatchPlan::adapter_id` and audit entries.
pub const ADAPTER_ID: &str = "terminal.ghostty";

/// Default Ghostty user config path: macOS uses `Application Support`, other
/// platforms follow XDG (`$XDG_CONFIG_HOME/ghostty/config`).
pub fn default_user_config_path(env: &EnvDirs) -> PathBuf {
    match env.platform {
        Platform::MacOs => env.app_data.join("com.mitchellh.ghostty").join("config"),
        _ => env.config_home.join("ghostty").join("config"),
    }
}

/// Default FormaDeck-managed Ghostty directory.
pub fn default_managed_dir(env: &EnvDirs) -> PathBuf {
    env.config_home.join("formadeck").join("ghostty")
}

/// Ghostty target adapter.
#[derive(Debug, Clone)]
pub struct GhosttyAdapter {
    user_config_path: PathBuf,
    managed_dir: PathBuf,
}

impl GhosttyAdapter {
    pub fn new(user_config_path: impl Into<PathBuf>, managed_dir: impl Into<PathBuf>) -> Self {
        Self {
            user_config_path: user_config_path.into(),
            managed_dir: managed_dir.into(),
        }
    }

    pub fn from_env() -> Self {
        Self::from_env_dirs(&env_dirs_from_env())
    }

    pub fn from_env_dirs(env: &EnvDirs) -> Self {
        Self::new(default_user_config_path(env), default_managed_dir(env))
    }

    pub fn user_config_path(&self) -> &Path {
        &self.user_config_path
    }

    pub fn managed_dir(&self) -> &Path {
        &self.managed_dir
    }

    pub fn managed_config_path(&self) -> PathBuf {
        self.managed_dir.join("ghostty.conf")
    }

    pub fn shader_path(&self) -> PathBuf {
        self.managed_dir.join("uiflow.glsl")
    }

    /// Plan every file this adapter owns for `theme`. Read-only: no file is
    /// modified here.
    pub fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet> {
        theme.validate()?;
        let active_shader = theme.shaders.iter().find(|pass| pass.enabled);
        let shader_path = self.shader_path();
        let managed_conf =
            render_managed_conf(theme, active_shader.map(|_| shader_path.as_path()))?;

        let mut artifacts = Vec::new();
        artifacts.push(build_replace_patch(
            self.managed_config_path(),
            managed_conf,
        )?);
        if let Some(pass) = active_shader {
            artifacts.push(build_replace_patch(
                shader_path.clone(),
                render_glsl_shader(pass),
            )?);
        }

        let existing = read_optional(&self.user_config_path)?;
        let include_line = format!(
            "config-file = ?{}",
            quote_config_value(&self.managed_config_path().to_string_lossy())
        );
        let updated = upsert_marker_block(
            existing.as_deref().unwrap_or(""),
            "#",
            &[include_line],
            MarkerPlacement::End,
        );
        let primary = build_replace_patch_with_existing(
            self.user_config_path.clone(),
            existing.as_deref(),
            updated,
        );

        Ok(FilePatchSet::new(ADAPTER_ID, primary, artifacts))
    }

    /// Remove FormaDeck-managed files and the managed marker block.
    pub fn reset_sync(&self) -> CoreResult<()> {
        remove_file_if_exists(&self.managed_config_path())?;
        remove_file_if_exists(&self.shader_path())?;
        if let Some(existing) = read_optional(&self.user_config_path)? {
            let stripped = strip_marker_block(&existing, "#");
            if stripped != existing {
                crate::terminals::patchkit::write_file_atomic(&self.user_config_path, stripped.as_bytes())?;
            }
        }
        Ok(())
    }
}

impl TargetAdapter for GhosttyAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "Ghostty"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Terminal
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        Box::pin(async move {
            Ok(self.user_config_path.exists() || self.managed_config_path().exists())
        })
    }

    fn apply_theme(&self, theme: &ThemeManifest) -> BoxFuture<'_, CoreResult<PatchPlan>> {
        let planned = self.plan(theme).and_then(|set| set.primary_plan());
        Box::pin(async move { planned })
    }

    fn reset(&self) -> BoxFuture<'_, CoreResult<()>> {
        Box::pin(async move { self.reset_sync() })
    }
}

fn push_line(out: &mut String, line: impl AsRef<str>) {
    out.push_str(line.as_ref());
    out.push('\n');
}

/// Render the managed `ghostty.conf`.
pub fn render_managed_conf(
    theme: &ThemeManifest,
    shader_path: Option<&Path>,
) -> CoreResult<String> {
    let tokens = &theme.tokens;
    let typography = &theme.typography;
    let terminal = &theme.ergonomics.terminal;
    let background = normalize_color(&tokens.background)?;
    let foreground = normalize_color(&tokens.foreground)?;
    let cursor = normalize_color(&tokens.cursor)?;
    let selection = composite_over(&tokens.selection, &tokens.background)?;

    let mut out = String::new();
    push_line(
        &mut out,
        "# Managed by FormaDeck for Ghostty. Do not edit; changes are overwritten on theme sync.",
    );
    push_line(
        &mut out,
        format!("# Theme: {} ({} v{})", theme.name, theme.id, theme.version),
    );
    push_line(&mut out, format!("background = {background}"));
    push_line(&mut out, format!("foreground = {foreground}"));
    push_line(&mut out, format!("cursor-color = {cursor}"));
    push_line(&mut out, format!("cursor-text = {background}"));
    push_line(&mut out, format!("selection-background = {selection}"));
    push_line(&mut out, format!("selection-foreground = {foreground}"));
    for (index, color) in tokens.ansi.iter().enumerate() {
        push_line(
            &mut out,
            format!("palette = {index}={}", normalize_color(color)?),
        );
    }
    push_line(
        &mut out,
        format!(
            "font-family = {}",
            quote_config_value(&typography.mono_family)
        ),
    );
    push_line(
        &mut out,
        format!("font-size = {}", format_number(typography.mono_size_px)),
    );
    push_line(
        &mut out,
        format!(
            "cursor-style = {}",
            match terminal.cursor_style {
                uiflow_core::TerminalCursorStyle::Bar => "bar",
                uiflow_core::TerminalCursorStyle::Block => "block",
                uiflow_core::TerminalCursorStyle::Underline => "underline",
            }
        ),
    );
    push_line(
        &mut out,
        format!(
            "cursor-style-blink = {}",
            if terminal.cursor_blink {
                "true"
            } else {
                "false"
            }
        ),
    );
    push_line(
        &mut out,
        format!("background-opacity = {}", format_number(terminal.opacity)),
    );
    push_line(
        &mut out,
        format!("window-padding-x = {}", terminal.padding_x_px),
    );
    push_line(
        &mut out,
        format!("window-padding-y = {}", terminal.padding_y_px),
    );
    push_line(
        &mut out,
        format!("scrollback-limit = {}", terminal.scrollback_lines),
    );
    let extra_height = ((typography.line_height - 1.0) * 100.0).round();
    if extra_height > 0.0 {
        push_line(
            &mut out,
            format!("adjust-cell-height = {}%", format_number(extra_height)),
        );
    }
    if let Some(shader) = shader_path {
        push_line(
            &mut out,
            format!(
                "custom-shader = {}",
                quote_config_value(&shader.to_string_lossy())
            ),
        );
    }
    Ok(out)
}

fn sanitize_identifier(name: &str) -> String {
    let mut out = String::new();
    for (index, ch) in name.chars().enumerate() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            if index == 0 && ch.is_ascii_digit() {
                out.push('_');
            }
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('u');
    }
    out
}

/// Render a ShaderToy-compatible GLSL fragment shader for Ghostty's
/// `custom-shader` option from a theme shader pass.
pub fn render_glsl_shader(pass: &ShaderPass) -> String {
    let strength = pass.uniforms.get("intensity").copied().unwrap_or(0.15);
    let mut out = String::new();
    push_line(
        &mut out,
        format!(
            "// Generated by FormaDeck from theme shader pass '{}' ({}).",
            pass.name,
            shader_kind_slug(pass.kind)
        ),
    );
    push_line(
        &mut out,
        "// ShaderToy-compatible fragment shader for Ghostty custom-shader.",
    );
    push_line(
        &mut out,
        "// Source entry in theme manifest: ".to_string() + pass.entry_path.as_str(),
    );
    for (name, value) in &pass.uniforms {
        push_line(
            &mut out,
            format!(
                "const float u_{} = {:.4};",
                sanitize_identifier(name),
                value
            ),
        );
    }
    push_line(&mut out, "vec3 formadeck_hash3(vec2 p) {");
    push_line(&mut out, "    vec3 p3 = fract(vec3(p.xyx) * 0.1031);");
    push_line(&mut out, "    p3 += dot(p3, p3.yzx + 33.33);");
    push_line(&mut out, "    return fract((p3.xxy + p3.yzz) * p3.zyx);");
    push_line(&mut out, "}");
    push_line(&mut out, "");
    push_line(
        &mut out,
        "void mainImage(out vec4 fragColor, in vec2 fragCoord) {",
    );
    push_line(&mut out, "    vec2 uv = fragCoord / iResolution.xy;");
    push_line(&mut out, "    vec4 base = texture(iChannel0, uv);");
    push_line(&mut out, "    vec3 color = base.rgb;");
    push_line(&mut out, format!("    float strength = {:.4};", strength));
    match pass.kind {
        uiflow_core::ShaderKind::Crt => {
            push_line(
                &mut out,
                "    float scan = 0.94 + 0.06 * sin(uv.y * iResolution.y * 1.5);",
            );
            push_line(
                &mut out,
                "    float vignette = 1.0 - 0.35 * dot(uv - 0.5, uv - 0.5);",
            );
            push_line(&mut out, "    color *= scan * vignette;");
            push_line(
                &mut out,
                "    color += vec3(strength * 0.03, strength * 0.05, strength * 0.08);",
            );
        }
        uiflow_core::ShaderKind::Bloom => {
            push_line(
                &mut out,
                "    vec3 bright = max(color - vec3(0.55), vec3(0.0));",
            );
            push_line(&mut out, "    color += bright * strength * 2.0;");
        }
        uiflow_core::ShaderKind::Scanlines => {
            push_line(
                &mut out,
                "    float scan = 0.96 + 0.04 * sin(uv.y * iResolution.y * 1.5);",
            );
            push_line(&mut out, "    color *= scan;");
        }
        uiflow_core::ShaderKind::Grain => {
            push_line(
                &mut out,
                "    float noise = formadeck_hash3(vec3(fragCoord, iTime)).x;",
            );
            push_line(&mut out, "    color += (noise - 0.5) * strength;");
        }
        uiflow_core::ShaderKind::Blur => {
            push_line(&mut out, "    vec2 texel = 1.0 / iResolution.xy;");
            push_line(&mut out, "    float radius = strength * 4.0;");
            push_line(&mut out, "    vec3 blurred = base.rgb * 0.4;");
            push_line(
                &mut out,
                "    blurred += texture(iChannel0, uv + vec2(texel.x, 0.0) * radius).rgb * 0.15;",
            );
            push_line(
                &mut out,
                "    blurred += texture(iChannel0, uv - vec2(texel.x, 0.0) * radius).rgb * 0.15;",
            );
            push_line(
                &mut out,
                "    blurred += texture(iChannel0, uv + vec2(0.0, texel.y) * radius).rgb * 0.15;",
            );
            push_line(
                &mut out,
                "    blurred += texture(iChannel0, uv - vec2(0.0, texel.y) * radius).rgb * 0.15;",
            );
            push_line(
                &mut out,
                "    color = mix(color, blurred, clamp(strength, 0.0, 1.0));",
            );
        }
        uiflow_core::ShaderKind::CustomGlsl | uiflow_core::ShaderKind::CustomWgsl => {
            push_line(
                &mut out,
                "    // Pass-through template: tune the effect below with the uniform constants above.",
            );
            push_line(&mut out, "    color *= 1.0 + strength * 0.0;");
        }
    }
    push_line(
        &mut out,
        "    fragColor = vec4(clamp(color, 0.0, 1.0), base.a);",
    );
    push_line(&mut out, "}");
    out
}
