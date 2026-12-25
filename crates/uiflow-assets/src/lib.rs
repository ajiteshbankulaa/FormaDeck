//! FormaDeck Assets (`uiflow-assets`) — owned by Agent D in Wave 1.
//!
//! Provides strict importers for Petdex/Codex, Clawd-on-Desk, and tinted-theming
//! packages, media and shader validators, curated starter pack loading, and an
//! ETag-cached multi-registry client that verifies SHA-256 and Ed25519 signatures
//! before safely extracting packages.

pub mod avatars;
pub mod error;
pub mod importers;
pub mod model;
pub mod pack;
pub mod paths;
pub mod registry;
pub mod themes;
pub mod validate;

pub use avatars::{verify_avatar_integrity, AvatarCatalog};
pub use error::{AssetsError, AssetsResult};
pub use importers::clawd::{
    import_clawd_theme_dir, import_clawd_theme_with, import_clawd_theme_with_id, ClawdImportOptions,
};
pub use importers::media::{
    detect_media_kind, validate_media, validate_media_auto, MediaInfo, MediaKind, MediaLimits,
    PackBudget, MAX_DECODED_DIMENSION, MAX_DECODED_SURFACE_PIXELS, MAX_MANIFEST_BYTES,
    MAX_PACK_BYTES,
};
pub use importers::petdex::{
    import_petdex_dir, import_petdex_dir_with_limits, import_petdex_files,
    import_petdex_files_with_limits, PetdexVersion, PETDEX_COLUMNS, PETDEX_FRAME_HEIGHT,
    PETDEX_FRAME_WIDTH, PETDEX_MANIFEST_FPS,
};
pub use importers::shader::{
    shader_language_for_path, validate_shader, validate_shader_bytes, validate_shader_file,
    ShaderLanguage, ALLOWED_SHADER_EXTENSIONS, MAX_SHADER_BYTES,
};
pub use importers::tinted::{
    import_tinted_file, import_tinted_yaml, import_tinted_yaml_with_id, ThemePack, TintedSystem,
};
pub use model::{
    primary_avatar_asset_path, AvatarAsset, AvatarClip, AvatarModel, AvatarSound, AvatarSource,
    FrameRect, LookDirection, SpriteAtlas, CANONICAL_STATE_ORDER,
};
pub use pack::{bundled_packs_dir, load_starter_packs, StarterPack, PACK_AVATAR_FILE, PACK_THEME_FILE, PACK_WORKFLOW_FILE};
pub use registry::{
    ArchiveLimits, ExtractionReport, FileIndexCache, IndexCache, IndexFetch, MemoryIndexCache,
    RegistryAuth, RegistryHub, RegistryKind, RegistryLimits, RegistrySearchHit, RegistrySnapshot,
    SignatureRequirement, StaticRegistryClient, UreqTransport, VerifiedPackage,
    DEFAULT_COMMUNITY_INDEX_URL,
};
pub use themes::ThemeCatalog;
pub use validate::{
    is_hex_color, is_hex_digest, is_valid_slug, slugify, validate_avatar_manifest,
    validate_theme_manifest, validate_workflow_manifest,
};
