//! Frozen core contracts for FormaDeck (`uiflow-core`).
//!
//! During Wave 1, this crate is FROZEN. Downstream agents must depend on these
//! types, traits, error enums, crypto helpers, and testing fixtures without
//! modifying `crates/uiflow-core/`.

use std::future::Future;
use std::pin::Pin;

pub mod crypto;
pub mod error;
pub mod stubs;
pub mod testing;
pub mod traits;
pub mod types;

/// Object-safe boxed future used across all core async traits so crates can
/// pass `Arc<dyn Trait>` without introducing extra proc-macro dependencies.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Schema version shared by all frozen v1 contracts.
pub const SCHEMA_VERSION_V1: &str = "1.0.0";

pub use crypto::{
    derive_key_from_passphrase, generate_ed25519_keypair, hex_decode, hex_encode, sha256_hex,
    sign_ed25519, verify_ed25519, EncryptedBlob, LocalE2eCipher,
};
pub use error::{CoreError, CoreResult};
pub use stubs::{
    InMemoryAuditSink, LocalJsonlAuditSink, NoopSyncProvider, OssDefaultPolicyEvaluator,
};
pub use traits::{
    AuditSink, AvatarRenderer, ConfigPatcher, EscalationTransport, EventSource, PolicyEvaluator,
    RegistryClient, SkillCompiler, SyncProvider, TargetAdapter,
};
pub use types::*;
