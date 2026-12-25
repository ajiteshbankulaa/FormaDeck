//! Base16 / Base24 (`tinted-theming`) YAML importer producing `ThemePack` tokens.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use uiflow_core::{
    AppearanceMode, ChatBubbleStyle, ChatDensity, ChatErgonomics, CompanionAnchor, CompanionConfig,
    EditorCursorStyle, EditorErgonomics, TerminalCursorStyle, TerminalErgonomics, ThemeErgonomics,
    ThemeManifest, ThemeTokens, ThemeTypography, WallpaperConfig, WallpaperFit, WallpaperKind,
    SCHEMA_VERSION_V1,
};

use crate::error::{AssetsError, AssetsResult};
use crate::importers::media::MAX_MANIFEST_BYTES;
use crate::validate::{is_hex_color, is_valid_slug, slugify, validate_theme_manifest};

/// Tinted-theming palette system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TintedSystem {
    Base16,
    Base24,
}

impl TintedSystem {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Base16 => "base16",
            Self::Base24 => "base24",
        }
    }

    /// Canonical palette token names (`base00`..`base0F` or `base00`..`base17`).
    pub fn base_keys(&self) -> Vec<String> {
        let count = match self {
            Self::Base16 => 16,
            Self::Base24 => 24,
        };
        (0..count).map(|i| format!("base{i:02X}")).collect()
    }
}

/// Imported theme tokens and metadata converted from a tinted-theming scheme.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemePack {
    pub id: String,
    pub name: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub system: TintedSystem,
    pub appearance: AppearanceMode,
    /// Normalized `baseXX` -> `#rrggbb` palette, including Base24 `base10`..`base17`.
    pub base_tokens: BTreeMap<String, String>,
    /// Semantic FormaDeck tokens derived from the palette.
    pub tokens: ThemeTokens,
}

fn yaml_error(line_no: usize, message: impl Into<String>) -> AssetsError {
    AssetsError::Yaml(format!("line {line_no}: {}", message.into()))
}

fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if q == b'"' && b == b'\\' {
                    i += 2;
                    continue;
                }
                if b == q {
                    if q == b'\'' && bytes.get(i + 1) == Some(&b'\'') {
                        i += 2;
                        continue;
                    }
                    quote = None;
                }
            }
            None => {
                if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
                    return &line[..i];
                }
            }
        }
        i += 1;
    }
    line
}

fn parse_scalar(raw: &str, line_no: usize) -> AssetsResult<String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(yaml_error(line_no, "missing scalar value"));
    }
    let bytes = value.as_bytes();
    if bytes[0] == b'"' {
        if bytes.len() < 2 || bytes[bytes.len() - 1] != b'"' {
            return Err(yaml_error(line_no, "unterminated double-quoted scalar"));
        }
        let mut out = String::new();
        let mut chars = value[1..value.len() - 1].chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        return Err(yaml_error(
                            line_no,
                            format!("unsupported escape sequence '\\{other}'"),
                        ));
                    }
                    None => return Err(yaml_error(line_no, "dangling escape in quoted scalar")),
                }
            } else {
                out.push(c);
            }
        }
        Ok(out)
    } else if bytes[0] == b'\'' {
        if bytes.len() < 2 || bytes[bytes.len() - 1] != b'\'' {
            return Err(yaml_error(line_no, "unterminated single-quoted scalar"));
        }
        Ok(value[1..value.len() - 1].replace("''", "'"))
    } else {
        if matches!(
            bytes[0],
            b'[' | b'{' | b'|' | b'>' | b'&' | b'*' | b'!' | b'%' | b'@' | b'`'
        ) {
            return Err(yaml_error(
                line_no,
                "unsupported YAML construct (flow collections, anchors, and block scalars are not allowed)",
            ));
        }
        Ok(value.to_string())
    }
}

fn parse_key(raw: &str, line_no: usize) -> AssetsResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(yaml_error(line_no, "missing mapping key"));
    }
    if trimmed.starts_with('"') || trimmed.starts_with('\'') {
        return parse_scalar(trimmed, line_no);
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(yaml_error(
            line_no,
            format!("unsupported mapping key '{trimmed}'"),
        ));
    }
    Ok(trimmed.to_string())
}

fn find_key_colon(content: &str) -> Option<usize> {
    let bytes = content.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b':' && (i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace()) {
            return Some(i);
        }
    }
    None
}

type TintedDoc = (BTreeMap<String, String>, BTreeMap<String, String>);

fn parse_tinted_document(yaml: &str) -> AssetsResult<TintedDoc> {
    let mut top: BTreeMap<String, String> = BTreeMap::new();
    let mut palette: BTreeMap<String, String> = BTreeMap::new();
    let mut section: Option<String> = None;
    for (index, raw_line) in yaml.lines().enumerate() {
        let line_no = index + 1;
        let trimmed_line = raw_line.trim();
        if trimmed_line == "---" || trimmed_line == "..." {
            continue;
        }
        if raw_line.contains('\t') {
            return Err(yaml_error(line_no, "tab characters are not allowed in YAML"));
        }
        let without_comment = strip_comment(raw_line);
        if without_comment.trim().is_empty() {
            continue;
        }
        let indent = without_comment.len() - without_comment.trim_start_matches(' ').len();
        let content = without_comment.trim_start_matches(' ');
        let Some(colon) = find_key_colon(content) else {
            return Err(yaml_error(line_no, "expected 'key: value' or 'key:'"));
        };
        let key = parse_key(&content[..colon], line_no)?;
        let value_raw = content[colon + 1..].trim();
        if indent == 0 {
            section = None;
            if value_raw.is_empty() {
                if key != "palette" {
                    return Err(yaml_error(
                        line_no,
                        format!("nested mappings are only supported for 'palette', got '{key}'"),
                    ));
                }
                section = Some(key);
            } else {
                if key == "palette" {
                    return Err(yaml_error(line_no, "'palette' must be a mapping block"));
                }
                let value = parse_scalar(value_raw, line_no)?;
                if top.insert(key.clone(), value).is_some() {
                    return Err(yaml_error(line_no, format!("duplicate key '{key}'")));
                }
            }
        } else {
            let Some(current) = section.as_deref() else {
                return Err(yaml_error(
                    line_no,
                    "unexpected indented line outside a mapping block",
                ));
            };
            if current != "palette" {
                return Err(yaml_error(
                    line_no,
                    format!("nested keys are not supported inside '{current}'"),
                ));
            }
            if value_raw.is_empty() {
                return Err(yaml_error(
                    line_no,
                    format!("palette token '{key}' is missing a value"),
                ));
            }
            let value = parse_scalar(value_raw, line_no)?;
            if palette.insert(key.clone(), value).is_some() {
                return Err(yaml_error(line_no, format!("duplicate palette token '{key}'")));
            }
        }
    }
    Ok((top, palette))
}

fn normalize_hex_color(value: &str) -> Option<String> {
    let hex = value.strip_prefix('#')?;
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("#{}", hex.to_ascii_lowercase()))
    } else {
        None
    }
}

fn normalize_palette_key(key: &str) -> Option<String> {
    let lower = key.to_ascii_lowercase();
    let suffix = lower.strip_prefix("base")?;
    if suffix.len() == 2 && suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("base{}", suffix.to_ascii_uppercase()))
    } else {
        None
    }
}

fn derive_appearance(background_hex: &str) -> AppearanceMode {
    let channel = |range: std::ops::Range<usize>| -> f64 {
        u8::from_str_radix(background_hex.get(range).unwrap_or("00"), 16).unwrap_or(0) as f64 / 255.0
    };
    let linear = |c: f64| -> f64 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance =
        0.2126 * linear(channel(1..3)) + 0.7152 * linear(channel(3..5)) + 0.0722 * linear(channel(5..7));
    if luminance < 0.4 {
        AppearanceMode::Dark
    } else {
        AppearanceMode::Light
    }
}

fn build_tokens(system: TintedSystem, palette: &BTreeMap<String, String>) -> ThemeTokens {
    let get = |key: &str| -> String {
        palette
            .get(key)
            .cloned()
            .unwrap_or_else(|| "#000000".to_string())
    };
    let ansi: [String; 16] = match system {
        TintedSystem::Base16 => [
            get("base00"),
            get("base08"),
            get("base0B"),
            get("base0A"),
            get("base0D"),
            get("base0E"),
            get("base0C"),
            get("base05"),
            // Base16 has no dedicated bright colors: reuse the normal accents and
            // reserve base03/base07 as bright black/bright white.
            get("base03"),
            get("base08"),
            get("base0B"),
            get("base0A"),
            get("base0D"),
            get("base0E"),
            get("base0C"),
            get("base07"),
        ],
        // Base24 defines bright ANSI colors in base10..base17:
        // bright black, red, green, yellow, blue, magenta, cyan, white.
        TintedSystem::Base24 => [
            get("base00"),
            get("base08"),
            get("base0B"),
            get("base0A"),
            get("base0D"),
            get("base0E"),
            get("base0C"),
            get("base05"),
            get("base10"),
            get("base11"),
            get("base12"),
            get("base13"),
            get("base14"),
            get("base15"),
            get("base16"),
            get("base17"),
        ],
    };
    ThemeTokens {
        background: get("base00"),
        surface: get("base01"),
        surface_elevated: get("base02"),
        foreground: get("base05"),
        muted_foreground: get("base04"),
        border: get("base02"),
        accent: get("base0D"),
        accent_foreground: get("base00"),
        success: get("base0B"),
        warning: get("base0A"),
        danger: get("base08"),
        info: get("base0C"),
        selection: get("base02"),
        cursor: get("base05"),
        ansi,
    }
}

impl ThemePack {
    /// Parse a tinted-theming Base16 or Base24 YAML document; the id is derived from
    /// the `slug` field when present, otherwise from `name`.
    pub fn from_tinted_yaml(yaml: &str) -> AssetsResult<Self> {
        let (top, palette) = parse_tinted_document(yaml)?;
        Self::from_parts(top, palette, None)
    }

    /// Parse a tinted-theming document with an explicit schema-valid theme id.
    pub fn from_tinted_yaml_with_id(yaml: &str, id: &str) -> AssetsResult<Self> {
        let (top, palette) = parse_tinted_document(yaml)?;
        Self::from_parts(top, palette, Some(id))
    }

    /// Read and parse a tinted-theming YAML file.
    pub fn from_tinted_file(path: &Path) -> AssetsResult<Self> {
        let metadata = fs::metadata(path)?;
        if metadata.len() > MAX_MANIFEST_BYTES {
            return Err(AssetsError::LimitExceeded(format!(
                "tinted-theming file is {} bytes, above the {MAX_MANIFEST_BYTES} byte manifest limit",
                metadata.len()
            )));
        }
        let yaml = fs::read_to_string(path)?;
        Self::from_tinted_yaml(&yaml)
    }

    fn from_parts(
        top: BTreeMap<String, String>,
        palette: BTreeMap<String, String>,
        forced_id: Option<&str>,
    ) -> AssetsResult<Self> {
        for key in top.keys() {
            if !matches!(
                key.as_str(),
                "system" | "name" | "author" | "description" | "variant" | "slug"
            ) {
                return Err(AssetsError::InvalidManifest(format!(
                    "unknown top-level tinted-theming key '{key}'"
                )));
            }
        }
        let name = top
            .get("name")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AssetsError::InvalidManifest(
                    "tinted-theming YAML requires a non-empty 'name'".to_string(),
                )
            })?;
        let author = top
            .get("author")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let description = top
            .get("description")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut base_tokens: BTreeMap<String, String> = BTreeMap::new();
        for (key, value) in palette {
            let Some(canonical) = normalize_palette_key(&key) else {
                return Err(AssetsError::InvalidManifest(format!(
                    "palette token '{key}' must be named base00..base17"
                )));
            };
            let Some(color) = normalize_hex_color(&value) else {
                return Err(AssetsError::InvalidManifest(format!(
                    "palette token '{canonical}' value '{value}' must be a #rrggbb color"
                )));
            };
            base_tokens.insert(canonical, color);
        }

        let system = match top.get("system").map(|s| s.trim().to_ascii_lowercase()) {
            Some(system) if system == "base16" => TintedSystem::Base16,
            Some(system) if system == "base24" => TintedSystem::Base24,
            Some(other) => {
                return Err(AssetsError::UnsupportedFormat(format!(
                    "unsupported tinted-theming system '{other}'; expected base16 or base24"
                )));
            }
            None => {
                let has_base24_extras = (10..=23).any(|i| base_tokens.contains_key(&format!("base{i:02X}")));
                if has_base24_extras {
                    TintedSystem::Base24
                } else {
                    TintedSystem::Base16
                }
            }
        };
        let required = system.base_keys();
        for key in &required {
            if !base_tokens.contains_key(key) {
                return Err(AssetsError::InvalidManifest(format!(
                    "{} scheme is missing palette token '{key}'",
                    system.as_str()
                )));
            }
        }
        for key in base_tokens.keys() {
            if !required.contains(key) {
                return Err(AssetsError::InvalidManifest(format!(
                    "{} scheme must not define palette token '{key}'",
                    system.as_str()
                )));
            }
        }

        let appearance = match top.get("variant").map(|s| s.trim().to_ascii_lowercase()) {
            Some(variant) if variant == "dark" => AppearanceMode::Dark,
            Some(variant) if variant == "light" => AppearanceMode::Light,
            Some(other) => {
                return Err(AssetsError::InvalidManifest(format!(
                    "variant '{other}' must be 'dark' or 'light'"
                )));
            }
            None => derive_appearance(
                base_tokens
                    .get("base00")
                    .map(String::as_str)
                    .unwrap_or("#000000"),
            ),
        };

        let id = match forced_id {
            Some(id) => {
                if !is_valid_slug(id) {
                    return Err(AssetsError::InvalidManifest(format!(
                        "theme id '{id}' must match ^[a-z0-9][a-z0-9._-]{{1,63}}$"
                    )));
                }
                id.to_string()
            }
            None => {
                let hint = top
                    .get("slug")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| name.clone());
                slugify(&hint, &name)
            }
        };
        if author.as_deref().is_some_and(|a| a.chars().count() > 120) {
            return Err(AssetsError::InvalidManifest(
                "author must be at most 120 characters".to_string(),
            ));
        }
        let tokens = build_tokens(system, &base_tokens);
        Ok(Self {
            id,
            name,
            author,
            description,
            system,
            appearance,
            base_tokens,
            tokens,
        })
    }

    /// Build a complete, schema-valid `L1_THEME` manifest with standard FormaDeck ergonomics.
    pub fn to_manifest(&self) -> AssetsResult<ThemeManifest> {
        let manifest = ThemeManifest {
            schema_version: SCHEMA_VERSION_V1.to_string(),
            id: self.id.clone(),
            name: self.name.clone(),
            author: self
                .author
                .clone()
                .unwrap_or_else(|| "Unknown".to_string()),
            version: "1.0.0".to_string(),
            capability_tier: uiflow_core::CapabilityTier::L1Theme,
            appearance: self.appearance,
            tokens: self.tokens.clone(),
            typography: ThemeTypography {
                ui_family: "Inter".to_string(),
                mono_family: "JetBrains Mono".to_string(),
                ui_size_px: 13.0,
                mono_size_px: 13.0,
                line_height: 1.5,
                ligatures: true,
            },
            shaders: Vec::new(),
            wallpaper: WallpaperConfig {
                kind: WallpaperKind::Solid,
                source: self.tokens.background.clone(),
                opacity: 1.0,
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
                    code_block_theme: self.id.clone(),
                },
            },
            companion: CompanionConfig {
                avatar_id: None,
                anchor: CompanionAnchor::BottomRight,
                scale: 1.0,
                opacity: 0.95,
                click_through: false,
                react_to_events: true,
                muted: false,
            },
        };
        validate_theme_manifest(&manifest)?;
        Ok(manifest)
    }

    /// Apply this pack's identity and tokens onto an existing manifest template.
    pub fn apply_to_manifest(&self, template: &ThemeManifest) -> AssetsResult<ThemeManifest> {
        let mut manifest = template.clone();
        manifest.id = self.id.clone();
        manifest.name = self.name.clone();
        if let Some(author) = &self.author {
            manifest.author = author.clone();
        }
        manifest.appearance = self.appearance;
        manifest.tokens = self.tokens.clone();
        validate_theme_manifest(&manifest)?;
        Ok(manifest)
    }
}

/// Parse a tinted-theming Base16/Base24 YAML document into a [`ThemePack`].
///
/// No shader, wallpaper, or asset files are read: this converts palette tokens only.
/// Use [`validate_shader`](crate::importers::shader::validate_shader) and
/// [`validate_media`](crate::importers::media::validate_media) before packaging files.
pub fn import_tinted_yaml(yaml: &str) -> AssetsResult<ThemePack> {
    ThemePack::from_tinted_yaml(yaml)
}

/// Parse a tinted-theming YAML document with an explicit theme id.
pub fn import_tinted_yaml_with_id(yaml: &str, id: &str) -> AssetsResult<ThemePack> {
    ThemePack::from_tinted_yaml_with_id(yaml, id)
}

/// Read a tinted-theming YAML file from disk.
pub fn import_tinted_file(path: &Path) -> AssetsResult<ThemePack> {
    ThemePack::from_tinted_file(path)
}

/// True when `value` is a `#rrggbb` palette color (helper re-exported for callers).
pub fn is_palette_color(value: &str) -> bool {
    is_hex_color(value)
}
