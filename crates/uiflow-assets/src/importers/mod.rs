//! Format importers and strict validators for external theme and avatar packages.

pub mod clawd;
pub mod media;
pub mod petdex;
pub mod shader;
pub mod tinted;

pub use clawd::{
    import_clawd_theme_dir, import_clawd_theme_with, import_clawd_theme_with_id, ClawdImportOptions,
};
pub use media::{
    detect_media_kind, validate_media, validate_media_auto, MediaInfo, MediaKind, MediaLimits,
    PackBudget, MAX_DECODED_DIMENSION, MAX_DECODED_SURFACE_PIXELS, MAX_MANIFEST_BYTES,
    MAX_PACK_BYTES,
};
pub use petdex::{
    import_petdex_dir, import_petdex_dir_with_limits, import_petdex_files,
    import_petdex_files_with_limits, PetdexVersion, PETDEX_COLUMNS, PETDEX_FRAME_HEIGHT,
    PETDEX_FRAME_WIDTH, PETDEX_MANIFEST_FPS,
};
pub use shader::{
    shader_language_for_path, validate_shader, validate_shader_bytes, validate_shader_file,
    ShaderLanguage, ALLOWED_SHADER_EXTENSIONS, MAX_SHADER_BYTES,
};
pub use tinted::{
    import_tinted_file, import_tinted_yaml, import_tinted_yaml_with_id, ThemePack, TintedSystem,
};
