//! Windows Terminal adapter: JSONC operations for `schemes[]` and
//! `profiles.defaults` plus a generated HLSL pixel shader.
//!
//! Supports both Microsoft Store (packaged) and unpackaged settings paths.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value as JsonValue};
use uiflow_core::{
    BoxFuture, CoreResult, PatchOp, PatchPlan, ShaderPass, TargetAdapter, TargetKind,
    TerminalCursorStyle, ThemeManifest,
};

use super::patchkit::{
    apply_jsonc_ops, build_config_patch, build_replace_patch, composite_over, env_dirs_from_env,
    normalize_color, read_optional, remove_file_if_exists, shader_kind_slug, ConfigFormat, EnvDirs,
    FilePatchSet,
};

pub const ADAPTER_ID: &str = "terminal.windows-terminal";

/// Name of the generated color scheme and `profiles.defaults.colorScheme` value.
pub const SCHEME_NAME: &str = "FormaDeck";

/// Store package family directory for stable Windows Terminal.
pub const STORE_PACKAGE_DIR: &str = "Microsoft.WindowsTerminal_8wekyb3d8bbwe";

/// Packaged (Microsoft Store) Windows Terminal `settings.json` path.
pub fn store_settings_path(local_app_data: &Path) -> PathBuf {
    local_app_data
        .join("Packages")
        .join(STORE_PACKAGE_DIR)
        .join("LocalState")
        .join("settings.json")
}

/// Unpackaged Windows Terminal `settings.json` path.
pub fn unpackaged_settings_path(local_app_data: &Path) -> PathBuf {
    local_app_data
        .join("Microsoft")
        .join("Windows Terminal")
        .join("settings.json")
}

/// Default FormaDeck-managed Windows Terminal directory (shaders live here).
pub fn default_managed_dir(env: &EnvDirs) -> PathBuf {
    env.config_home.join("formadeck").join("windows-terminal")
}

/// Pick the Store path when present, otherwise the unpackaged path when
/// present, otherwise the Store path as the default target.
pub fn detect_settings_path(env: &EnvDirs) -> PathBuf {
    let store = store_settings_path(&env.local_app_data);
    if store.exists() {
        return store;
    }
    let unpackaged = unpackaged_settings_path(&env.local_app_data);
    if unpackaged.exists() {
        return unpackaged;
    }
    store
}

/// Windows Terminal target adapter.
#[derive(Debug, Clone)]
pub struct WindowsTerminalAdapter {
    settings_path: PathBuf,
    managed_dir: PathBuf,
}

impl WindowsTerminalAdapter {
    pub fn new(settings_path: impl Into<PathBuf>, managed_dir: impl Into<PathBuf>) -> Self {
        Self {
            settings_path: settings_path.into(),
            managed_dir: managed_dir.into(),
        }
    }

    /// Target the Store (packaged) settings file for `env`.
    pub fn store(env: &EnvDirs) -> Self {
        Self::new(
            store_settings_path(&env.local_app_data),
            default_managed_dir(env),
        )
    }

    /// Target the unpackaged settings file for `env`.
    pub fn unpackaged(env: &EnvDirs) -> Self {
        Self::new(
            unpackaged_settings_path(&env.local_app_data),
            default_managed_dir(env),
        )
    }

    pub fn from_env() -> Self {
        Self::from_env_dirs(&env_dirs_from_env())
    }

    pub fn from_env_dirs(env: &EnvDirs) -> Self {
        Self::new(detect_settings_path(env), default_managed_dir(env))
    }

    pub fn settings_path(&self) -> &Path {
        &self.settings_path
    }

    pub fn managed_dir(&self) -> &Path {
        &self.managed_dir
    }

    pub fn shader_path(&self) -> PathBuf {
        self.managed_dir.join("uiflow.hlsl")
    }

    /// Plan JSONC settings ops and the optional HLSL shader artifact.
    pub fn plan(&self, theme: &ThemeManifest) -> CoreResult<FilePatchSet> {
        theme.validate()?;
        let active_shader = theme.shaders.iter().find(|pass| pass.enabled);
        let shader_path = self.shader_path();
        let ops = build_ops(theme, active_shader.map(|_| shader_path.as_path()))?;
        let primary = build_config_patch(self.settings_path.clone(), ConfigFormat::Jsonc, ops)?;

        let mut artifacts = Vec::new();
        if let Some(pass) = active_shader {
            artifacts.push(build_replace_patch(shader_path, render_hlsl_shader(pass))?);
        }
        Ok(FilePatchSet::new(ADAPTER_ID, primary, artifacts))
    }

    /// Remove the FormaDeck pixel shader reference from `settings.json` and
    /// delete the generated HLSL shader. Every other user setting is preserved.
    pub fn reset_sync(&self) -> CoreResult<()> {
        if let Some(current) = read_optional(&self.settings_path)? {
            let cleaned = apply_jsonc_ops(
                &current,
                &[PatchOp::RemoveKey {
                    path: "profiles.defaults[\"experimental.pixelShaderPath\"]".into(),
                }],
            )?;
            if cleaned != current {
                if let Some(parent) = self.settings_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&self.settings_path, cleaned)?;
            }
        }
        remove_file_if_exists(&self.shader_path())
    }
}

impl TargetAdapter for WindowsTerminalAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "Windows Terminal"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Terminal
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        Box::pin(async move { Ok(self.settings_path.exists() || self.shader_path().exists()) })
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

/// Build the JSONC `SetKey` operations for Windows Terminal `settings.json`.
pub fn build_ops(theme: &ThemeManifest, shader_path: Option<&Path>) -> CoreResult<Vec<PatchOp>> {
    let tokens = &theme.tokens;
    let typography = &theme.typography;
    let terminal = &theme.ergonomics.terminal;

    let mut scheme = Map::new();
    scheme.insert("name".into(), json!(SCHEME_NAME));
    scheme.insert(
        "background".into(),
        json!(normalize_color(&tokens.background)?),
    );
    scheme.insert(
        "foreground".into(),
        json!(normalize_color(&tokens.foreground)?),
    );
    scheme.insert(
        "cursorColor".into(),
        json!(normalize_color(&tokens.cursor)?),
    );
    scheme.insert(
        "selectionBackground".into(),
        json!(composite_over(&tokens.selection, &tokens.background)?),
    );
    let names = [
        ("black", 0usize),
        ("red", 1),
        ("green", 2),
        ("yellow", 3),
        ("blue", 4),
        ("magenta", 5),
        ("cyan", 6),
        ("white", 7),
    ];
    for (name, index) in names {
        scheme.insert(
            name.to_string(),
            json!(normalize_color(&tokens.ansi[index])?),
        );
    }
    let bright_names = [
        ("brightBlack", 8usize),
        ("brightRed", 9),
        ("brightGreen", 10),
        ("brightYellow", 11),
        ("brightBlue", 12),
        ("brightMagenta", 13),
        ("brightCyan", 14),
        ("brightWhite", 15),
    ];
    for (name, index) in bright_names {
        scheme.insert(
            name.to_string(),
            json!(normalize_color(&tokens.ansi[index])?),
        );
    }

    let mut ops = Vec::new();
    ops.push(PatchOp::SetKey {
        path: "schemes[name=FormaDeck]".into(),
        value: JsonValue::Object(scheme),
    });
    ops.push(PatchOp::SetKey {
        path: "profiles.defaults.colorScheme".into(),
        value: json!(SCHEME_NAME),
    });
    ops.push(PatchOp::SetKey {
        path: "profiles.defaults.font.face".into(),
        value: json!(typography.mono_family),
    });
    ops.push(PatchOp::SetKey {
        path: "profiles.defaults.font.size".into(),
        value: json!(typography.mono_size_px.round() as i64),
    });
    ops.push(PatchOp::SetKey {
        path: "profiles.defaults.opacity".into(),
        value: json!((terminal.opacity * 100.0).round().clamp(0.0, 100.0) as i64),
    });
    ops.push(PatchOp::SetKey {
        path: "profiles.defaults.padding".into(),
        value: json!(format!(
            "{}, {}",
            terminal.padding_x_px, terminal.padding_y_px
        )),
    });
    ops.push(PatchOp::SetKey {
        path: "profiles.defaults.cursorShape".into(),
        value: json!(match terminal.cursor_style {
            TerminalCursorStyle::Bar => "bar",
            TerminalCursorStyle::Block => "filledBox",
            TerminalCursorStyle::Underline => "underscore",
        }),
    });
    ops.push(PatchOp::SetKey {
        path: "profiles.defaults.cursorColor".into(),
        value: json!(normalize_color(&tokens.cursor)?),
    });
    if let Some(path) = shader_path {
        ops.push(PatchOp::SetKey {
            path: "profiles.defaults[\"experimental.pixelShaderPath\"]".into(),
            value: JsonValue::String(path.to_string_lossy().into_owned()),
        });
    } else {
        // Do not leave a previous shader reference active when the new theme
        // has no enabled shader pass.
        ops.push(PatchOp::RemoveKey {
            path: "profiles.defaults[\"experimental.pixelShaderPath\"]".into(),
        });
    }
    Ok(ops)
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

/// Render an HLSL pixel shader compatible with Windows Terminal's
/// `experimental.pixelShaderPath` setting.
pub fn render_hlsl_shader(pass: &ShaderPass) -> String {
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
        "// Windows Terminal experimental pixel shader (profiles.defaults[\"experimental.pixelShaderPath\"]).",
    );
    push_line(
        &mut out,
        format!("// Source entry in theme manifest: {}", pass.entry_path),
    );
    for (name, value) in &pass.uniforms {
        push_line(
            &mut out,
            format!(
                "static const float u_{} = {:.4};",
                sanitize_identifier(name),
                value
            ),
        );
    }
    push_line(&mut out, "Texture2D shaderTexture;");
    push_line(&mut out, "SamplerState samplerState;");
    push_line(&mut out, "");
    push_line(&mut out, "cbuffer PixelShaderSettings {");
    push_line(&mut out, "  float Time;");
    push_line(&mut out, "  float Scale;");
    push_line(&mut out, "  float2 Resolution;");
    push_line(&mut out, "  float4 Background;");
    push_line(&mut out, "};");
    push_line(&mut out, "");
    push_line(
        &mut out,
        "float4 main(float4 pos : SV_POSITION, float2 tex : TEXCOORD) : SV_TARGET",
    );
    push_line(&mut out, "{");
    push_line(
        &mut out,
        "  float4 color = shaderTexture.Sample(samplerState, tex);",
    );
    push_line(&mut out, format!("  float strength = {:.4};", strength));
    match pass.kind {
        uiflow_core::ShaderKind::Crt => {
            push_line(
                &mut out,
                "  float scan = 0.94 + 0.06 * sin(tex.y * Resolution.y * 1.5);",
            );
            push_line(&mut out, "  float2 offset = tex - float2(0.5, 0.5);");
            push_line(
                &mut out,
                "  float vignette = 1.0 - 0.35 * dot(offset, offset);",
            );
            push_line(&mut out, "  color.rgb *= scan * vignette;");
            push_line(
                &mut out,
                "  color.rgb += float3(strength * 0.03, strength * 0.05, strength * 0.08);",
            );
        }
        uiflow_core::ShaderKind::Bloom => {
            push_line(
                &mut out,
                "  float3 bright = max(color.rgb - float3(0.55, 0.55, 0.55), float3(0.0, 0.0, 0.0));",
            );
            push_line(&mut out, "  color.rgb += bright * strength * 2.0;");
        }
        uiflow_core::ShaderKind::Scanlines => {
            push_line(
                &mut out,
                "  float scan = 0.96 + 0.04 * sin(tex.y * Resolution.y * 1.5);",
            );
            push_line(&mut out, "  color.rgb *= scan;");
        }
        uiflow_core::ShaderKind::Grain => {
            push_line(
                &mut out,
                "  float noise = frac(sin(dot(tex * Resolution + Time, float2(12.9898, 78.233))) * 43758.5453);",
            );
            push_line(&mut out, "  color.rgb += (noise - 0.5) * strength;");
        }
        uiflow_core::ShaderKind::Blur => {
            push_line(&mut out, "  float2 texel = 1.0 / Resolution;");
            push_line(&mut out, "  float radius = strength * 4.0;");
            push_line(&mut out, "  float3 blurred = color.rgb * 0.4;");
            push_line(
                &mut out,
                "  blurred += shaderTexture.Sample(samplerState, tex + float2(texel.x, 0.0) * radius).rgb * 0.15;",
            );
            push_line(
                &mut out,
                "  blurred += shaderTexture.Sample(samplerState, tex - float2(texel.x, 0.0) * radius).rgb * 0.15;",
            );
            push_line(
                &mut out,
                "  blurred += shaderTexture.Sample(samplerState, tex + float2(0.0, texel.y) * radius).rgb * 0.15;",
            );
            push_line(
                &mut out,
                "  blurred += shaderTexture.Sample(samplerState, tex - float2(0.0, texel.y) * radius).rgb * 0.15;",
            );
            push_line(
                &mut out,
                "  color.rgb = lerp(color.rgb, blurred, saturate(strength));",
            );
        }
        uiflow_core::ShaderKind::CustomGlsl | uiflow_core::ShaderKind::CustomWgsl => {
            push_line(
                &mut out,
                "  // Pass-through template: tune the effect below with the uniform constants above.",
            );
            push_line(&mut out, "  color.rgb *= 1.0 + strength * 0.0;");
        }
    }
    push_line(&mut out, "  return float4(saturate(color.rgb), color.a);");
    push_line(&mut out, "}");
    out
}
