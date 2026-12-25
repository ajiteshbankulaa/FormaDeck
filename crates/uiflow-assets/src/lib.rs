//! FormaDeck Assets (`uiflow-assets`) — owned by Agent D in Wave 1.
//!
//! Manages theme manifests, Avatar Model Hub packages, and Ed25519-verified
//! GitHub-hosted static registry indices.

pub mod avatars;
pub mod registry;
pub mod themes;

pub use avatars::AvatarCatalog;
pub use registry::StaticRegistryClient;
pub use themes::ThemeCatalog;
