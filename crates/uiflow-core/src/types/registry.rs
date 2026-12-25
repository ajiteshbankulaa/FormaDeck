use serde::{Deserialize, Serialize};

use crate::crypto::{sha256_hex, verify_ed25519};
use crate::error::{CoreError, CoreResult};
use crate::types::{CapabilityTier, MarketplaceTier};
use crate::SCHEMA_VERSION_V1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageKind {
    Theme,
    Avatar,
    Workflow,
    Bundle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistrySigningKey {
    pub key_id: String,
    pub public_key_hex: String,
    pub revoked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryPackage {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: PackageKind,
    pub description: String,
    pub author: String,
    pub license: String,
    pub homepage: Option<String>,
    pub capability_tier: CapabilityTier,
    pub marketplace_tier: MarketplaceTier,
    pub download_url: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub signature_ed25519: String,
    pub key_id: String,
    pub min_app_version: String,
    pub tags: Vec<String>,
}

/// Complete frozen GitHub-hosted static `registry.v1.json` index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryIndex {
    pub schema_version: String,
    pub registry_id: String,
    pub name: String,
    pub base_url: String,
    pub updated_at: String,
    pub signing_keys: Vec<RegistrySigningKey>,
    pub packages: Vec<RegistryPackage>,
}

impl RegistryIndex {
    pub fn validate(&self) -> CoreResult<()> {
        if self.schema_version != SCHEMA_VERSION_V1 {
            return Err(CoreError::Validation(format!(
                "unsupported registry schema_version: {}",
                self.schema_version
            )));
        }
        if self.signing_keys.is_empty() {
            return Err(CoreError::Validation(
                "registry index must declare at least one signing key".into(),
            ));
        }
        Ok(())
    }

    pub fn find_key(&self, key_id: &str) -> Option<&RegistrySigningKey> {
        self.signing_keys
            .iter()
            .find(|k| k.key_id == key_id && !k.revoked)
    }

    /// Verify downloaded package bytes against both the declared SHA-256 digest
    /// and the Ed25519 signature held by an active registry signing key.
    pub fn verify_package_bytes(&self, pkg: &RegistryPackage, bytes: &[u8]) -> CoreResult<()> {
        let key = self.find_key(&pkg.key_id).ok_or_else(|| {
            CoreError::InvalidSignature(format!(
                "signing key '{}' not found or revoked in registry '{}'",
                pkg.key_id, self.registry_id
            ))
        })?;

        let actual_digest = sha256_hex(bytes);
        if actual_digest != pkg.sha256 {
            return Err(CoreError::DigestMismatch {
                expected: pkg.sha256.clone(),
                actual: actual_digest,
            });
        }

        verify_ed25519(&key.public_key_hex, bytes, &pkg.signature_ed25519)
    }
}
