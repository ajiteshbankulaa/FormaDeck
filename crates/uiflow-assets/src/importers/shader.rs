//! Strict shader validator: allowlisted fragment-only GLSL/HLSL, under 16 KiB, no `#include`.

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::error::{AssetsError, AssetsResult};

/// Shaders must be strictly smaller than 16 KiB.
pub const MAX_SHADER_BYTES: usize = 16 * 1024;

/// File extensions accepted by the shader allowlist (lowercase, without dot).
pub const ALLOWED_SHADER_EXTENSIONS: &[&str] = &["frag", "fs", "glsl", "hlsl", "fx"];

const ALLOWED_VERSIONS: &[u32] = &[
    100, 110, 120, 130, 140, 150, 300, 310, 320, 330, 400, 410, 420, 430, 440, 450, 460,
];

const GLSL_EXTENSIONS: &[&str] = &[
    "GL_OES_standard_derivatives",
    "GL_EXT_shader_texture_lod",
    "GL_EXT_frag_depth",
    "GL_EXT_draw_buffers",
    "GL_ARB_texture_gather",
];

const GLSL_DIRECTIVES: &[&str] = &[
    "version", "extension", "define", "undef", "if", "ifdef", "ifndef", "elif", "else", "endif",
    "line", "error",
];

const HLSL_DIRECTIVES: &[&str] = &[
    "define", "undef", "if", "ifdef", "ifndef", "elif", "else", "endif", "line", "error",
];

const GLSL_FORBIDDEN_IDENTS: &[&str] = &[
    "gl_Position",
    "gl_PointSize",
    "gl_ClipDistance",
    "gl_CullDistance",
    "gl_VertexID",
    "gl_InstanceID",
    "gl_BaseVertex",
    "gl_BaseInstance",
    "gl_DrawID",
    "EmitVertex",
    "EndPrimitive",
    "gl_WorkGroupID",
    "gl_WorkGroupSize",
    "gl_LocalInvocationID",
    "gl_GlobalInvocationID",
    "gl_LocalInvocationIndex",
    "gl_NumWorkGroups",
    "local_size_x",
    "local_size_y",
    "local_size_z",
];

const LAYOUT_STAGE_QUALIFIERS: &[&str] = &[
    "triangles",
    "points",
    "lines",
    "lines_adjacency",
    "triangles_adjacency",
    "quads",
    "isolines",
    "vertices",
    "max_vertices",
    "triangle_strip",
    "line_strip",
    "local_size_x",
    "local_size_y",
    "local_size_z",
];

const HLSL_FORBIDDEN_IDENTS_LOWER: &[&str] = &[
    "groupshared",
    "numthreads",
    "sv_groupid",
    "sv_groupthreadid",
    "sv_groupindex",
    "sv_dispatchthreadid",
    "sv_vertexid",
    "sv_instanceid",
    "sv_pointsize",
    "sv_clipdistance",
    "sv_culldistance",
    "sv_domainlocation",
    "sv_tessfactor",
    "sv_insidetessfactor",
    "technique",
    "technique10",
    "technique11",
];

/// Shading language accepted by the validator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShaderLanguage {
    Glsl,
    Hlsl,
}

impl ShaderLanguage {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Glsl => "glsl",
            Self::Hlsl => "hlsl",
        }
    }
}

fn rejected(path: &str, reason: impl Into<String>) -> AssetsError {
    AssetsError::ShaderRejected {
        path: path.to_string(),
        reason: reason.into(),
    }
}

/// Map a shader file extension to its language. Returns `None` for anything not allowlisted.
pub fn shader_language_for_path(path: &str) -> Option<ShaderLanguage> {
    let file_name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let (_, ext) = file_name.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "frag" | "fs" | "glsl" => Some(ShaderLanguage::Glsl),
        "hlsl" | "fx" => Some(ShaderLanguage::Hlsl),
        _ => None,
    }
}

/// Validate a shader source string for `path`.
pub fn validate_shader(source: &str, path: &str) -> AssetsResult<ShaderLanguage> {
    if source.trim().is_empty() {
        return Err(rejected(path, "shader source is empty"));
    }
    if source.len() >= MAX_SHADER_BYTES {
        return Err(rejected(
            path,
            format!(
                "shader source is {} bytes; it must be smaller than 16 KB ({MAX_SHADER_BYTES} bytes)",
                source.len()
            ),
        ));
    }
    if source.contains('\0') {
        return Err(rejected(path, "shader source contains a NUL byte"));
    }
    if source
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(rejected(path, "shader source contains control characters"));
    }
    if source.contains("\\\n") || source.contains("\\\r\n") {
        return Err(rejected(
            path,
            "line continuations (backslash-newline) are not allowed in shaders",
        ));
    }
    let language = shader_language_for_path(path).ok_or_else(|| {
        rejected(
            path,
            format!(
                "shader extension is not allowlisted (allowed: {})",
                ALLOWED_SHADER_EXTENSIONS.join(", ")
            ),
        )
    })?;
    if let Some(keyword) = find_forbidden_include(source) {
        return Err(rejected(
            path,
            format!("preprocessor #{keyword} is not allowed in shaders"),
        ));
    }
    let stripped = strip_comments(source, path)?;
    verify_directives(&stripped, language, path)?;
    let tokens = identifier_tokens(&stripped);
    match language {
        ShaderLanguage::Glsl => {
            for token in &tokens {
                if GLSL_FORBIDDEN_IDENTS.contains(token) {
                    return Err(rejected(
                        path,
                        format!("'{token}' is not allowed in a fragment-only GLSL shader"),
                    ));
                }
            }
            check_layout_qualifiers(&stripped, path)?;
            if !contains_glsl_main(&stripped) {
                return Err(rejected(
                    path,
                    "GLSL fragment shader must define 'void main()'",
                ));
            }
        }
        ShaderLanguage::Hlsl => {
            for token in &tokens {
                let lower = token.to_ascii_lowercase();
                if HLSL_FORBIDDEN_IDENTS_LOWER.contains(&lower.as_str()) {
                    return Err(rejected(
                        path,
                        format!("'{token}' is not allowed in a fragment-only HLSL pixel shader"),
                    ));
                }
            }
            if !tokens.iter().any(|t| t.eq_ignore_ascii_case("sv_target")) {
                return Err(rejected(
                    path,
                    "HLSL pixel shader must declare an SV_Target output semantic",
                ));
            }
        }
    }
    Ok(language)
}

/// Validate raw shader bytes (UTF-8, size limit, then [`validate_shader`]).
pub fn validate_shader_bytes(bytes: &[u8], path: &str) -> AssetsResult<ShaderLanguage> {
    if bytes.is_empty() {
        return Err(rejected(path, "shader file is empty"));
    }
    if bytes.len() >= MAX_SHADER_BYTES {
        return Err(rejected(
            path,
            format!(
                "shader file is {} bytes; it must be smaller than 16 KB ({MAX_SHADER_BYTES} bytes)",
                bytes.len()
            ),
        ));
    }
    let source = std::str::from_utf8(bytes)
        .map_err(|e| rejected(path, format!("shader is not valid UTF-8: {e}")))?;
    validate_shader(source, path)
}

/// Read and validate a regular, non-symlink shader file without reading more than 16 KiB.
pub fn validate_shader_file(path: &Path) -> AssetsResult<ShaderLanguage> {
    let display = path.display().to_string();
    let metadata = fs::symlink_metadata(path).map_err(|e| {
        rejected(
            &display,
            format!("cannot read shader metadata: {e}"),
        )
    })?;
    if metadata.file_type().is_symlink() {
        return Err(rejected(
            &display,
            "shader must be a regular file, not a symlink",
        ));
    }
    if !metadata.file_type().is_file() {
        return Err(rejected(&display, "shader path is not a regular file"));
    }
    if metadata.len() >= MAX_SHADER_BYTES as u64 {
        return Err(rejected(
            &display,
            format!(
                "shader file is {} bytes; it must be smaller than 16 KB",
                metadata.len()
            ),
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    fs::File::open(path)
        .and_then(|file| {
            file.take(MAX_SHADER_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .map(|_| ())
        })
        .map_err(|e| rejected(&display, format!("cannot read shader: {e}")))?;
    validate_shader_bytes(&bytes, &display)
}

fn find_forbidden_include(source: &str) -> Option<&'static str> {
    let bytes = source.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'#' {
            continue;
        }
        let mut j = i + 1;
        while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
            j += 1;
        }
        let rest = &bytes[j..];
        for keyword in ["include", "import"] {
            let kw = keyword.as_bytes();
            if rest.len() >= kw.len() && rest[..kw.len()].eq_ignore_ascii_case(kw) {
                return Some(keyword);
            }
        }
    }
    None
}

fn strip_comments(source: &str, path: &str) -> AssetsResult<String> {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'/') {
            chars.next();
            while let Some(&next) = chars.peek() {
                if next == '\n' {
                    break;
                }
                chars.next();
            }
            continue;
        }
        if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut closed = false;
            let mut prev = '\0';
            for next in chars.by_ref() {
                if next == '\n' {
                    out.push('\n');
                }
                if prev == '*' && next == '/' {
                    closed = true;
                    break;
                }
                prev = next;
            }
            if !closed {
                return Err(rejected(path, "unterminated block comment"));
            }
            out.push(' ');
            continue;
        }
        out.push(c);
    }
    Ok(out)
}

fn verify_directives(stripped: &str, language: ShaderLanguage, path: &str) -> AssetsResult<()> {
    let allowed = match language {
        ShaderLanguage::Glsl => GLSL_DIRECTIVES,
        ShaderLanguage::Hlsl => HLSL_DIRECTIVES,
    };
    for (line_index, raw_line) in stripped.lines().enumerate() {
        let line_no = line_index + 1;
        let line = raw_line.trim_start();
        let Some(after_hash) = line.strip_prefix('#') else {
            continue;
        };
        let rest = after_hash.trim_start();
        let word_len = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        let word = &rest[..word_len];
        if word.is_empty() {
            return Err(rejected(
                path,
                format!("line {line_no}: empty preprocessor directive"),
            ));
        }
        let lower = word.to_ascii_lowercase();
        if !allowed.contains(&lower.as_str()) {
            return Err(rejected(
                path,
                format!(
                    "line {line_no}: preprocessor directive '#{word}' is not allowlisted (no #include, #import or #pragma)"
                ),
            ));
        }
        let args = rest[word_len..].trim();
        match (language, lower.as_str()) {
            (ShaderLanguage::Glsl, "version") => validate_glsl_version(args, path, line_no)?,
            (ShaderLanguage::Glsl, "extension") => validate_glsl_extension(args, path, line_no)?,
            _ => {}
        }
    }
    Ok(())
}

fn validate_glsl_version(args: &str, path: &str, line_no: usize) -> AssetsResult<()> {
    let mut parts = args.split_whitespace();
    let Some(number) = parts.next() else {
        return Err(rejected(path, format!("line {line_no}: #version is missing a version number")));
    };
    let Ok(version) = number.parse::<u32>() else {
        return Err(rejected(path, format!("line {line_no}: invalid #version number '{number}'")));
    };
    if !ALLOWED_VERSIONS.contains(&version) {
        return Err(rejected(path, format!("line {line_no}: #version {version} is not allowlisted")));
    }
    if let Some(profile) = parts.next() {
        let profile = profile.to_ascii_lowercase();
        let ok = match version {
            300 | 310 | 320 => profile == "es",
            100..=150 => false,
            _ => profile == "core" || profile == "compatibility",
        };
        if !ok {
            return Err(rejected(
                path,
                format!("line {line_no}: #version profile '{profile}' is not allowed for version {version}"),
            ));
        }
    }
    if parts.next().is_some() {
        return Err(rejected(path, format!("line {line_no}: unexpected tokens after #version")));
    }
    Ok(())
}

fn validate_glsl_extension(args: &str, path: &str, line_no: usize) -> AssetsResult<()> {
    let mut parts = args.split_whitespace();
    let (Some(name), Some(behavior)) = (parts.next(), parts.next()) else {
        return Err(rejected(path, format!("line {line_no}: #extension requires a name and behavior")));
    };
    if !matches!(behavior, "require" | "enable" | "warn" | "disable") {
        return Err(rejected(path, format!("line {line_no}: unsupported #extension behavior '{behavior}'")));
    }
    if name != "all" && !GLSL_EXTENSIONS.contains(&name) {
        return Err(rejected(path, format!("line {line_no}: #extension '{name}' is not allowlisted")));
    }
    if parts.next().is_some() {
        return Err(rejected(path, format!("line {line_no}: unexpected tokens after #extension")));
    }
    Ok(())
}

fn identifier_tokens(src: &str) -> Vec<&str> {
    let bytes = src.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            tokens.push(&src[start..i]);
        } else {
            i += 1;
        }
    }
    tokens
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn check_layout_qualifiers(src: &str, path: &str) -> AssetsResult<()> {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i + 6 <= bytes.len() {
        if &bytes[i..i + 6] == b"layout" {
            let before_ok = i == 0 || !is_ident_byte(bytes[i - 1]);
            let after_ok = i + 6 >= bytes.len() || !is_ident_byte(bytes[i + 6]);
            if before_ok && after_ok {
                let mut j = i + 6;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'(' {
                    let inner_start = j + 1;
                    let mut k = inner_start;
                    while k < bytes.len() && bytes[k] != b')' {
                        k += 1;
                    }
                    if k < bytes.len() {
                        for token in identifier_tokens(&src[inner_start..k]) {
                            if LAYOUT_STAGE_QUALIFIERS.contains(&token) {
                                return Err(rejected(
                                    path,
                                    format!(
                                        "layout qualifier '{token}' is not allowed in a fragment shader"
                                    ),
                                ));
                            }
                        }
                        i = k + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    Ok(())
}

fn contains_glsl_main(src: &str) -> bool {
    let bytes = src.as_bytes();
    for (idx, _) in src.match_indices("main") {
        let before_ok = idx == 0 || !is_ident_byte(bytes[idx - 1]);
        let end = idx + 4;
        let after_ok = end >= bytes.len() || !is_ident_byte(bytes[end]);
        if !before_ok || !after_ok {
            continue;
        }
        let prefix = src[..idx].trim_end();
        let Some(before_void) = prefix.strip_suffix("void") else {
            continue;
        };
        if before_void
            .as_bytes()
            .last()
            .is_some_and(|b| is_ident_byte(*b))
        {
            continue;
        }
        if src[end..].trim_start().starts_with('(') {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_line_continuation_and_spliced_include_bypasses() {
        let valid = "#version 330 core\nvoid main() {}\n";
        assert!(validate_shader(valid, "ok.frag").is_ok());
        for bad in [
            "#version 330 core\n#inc\\\nlude \"evil.glsl\"\nvoid main() {}\n",
            "#version 330 core\n#\\\ninclude \"evil.glsl\"\nvoid main() {}\n",
            "#version 330 core\nvoid main() { gl_Posi\\\ntion = vec4(0.0); }\n",
            "#version 330 core\r\n#inc\\\r\nlude \"evil.glsl\"\r\nvoid main() {}\r\n",
        ] {
            assert!(
                validate_shader(bad, "evil.frag").is_err(),
                "shader must be rejected: {bad:?}"
            );
        }
    }
}
