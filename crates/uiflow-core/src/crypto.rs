use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{CoreError, CoreResult};

/// Pure-Rust lowercase hexadecimal encoder.
pub fn hex_encode(bytes: &[u8]) -> String {
    const LUT: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(LUT[(b >> 4) as usize] as char);
        out.push(LUT[(b & 0x0f) as usize] as char);
    }
    out
}

/// Pure-Rust hexadecimal decoder rejecting odd lengths and non-hex characters.
pub fn hex_decode(input: &str) -> CoreResult<Vec<u8>> {
    if input.len() % 2 != 0 {
        return Err(CoreError::Crypto("hex string must have even length".into()));
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for &[hi_b, lo_b] in bytes.as_chunks::<2>().0 {
        let hi = decode_nibble(hi_b)?;
        let lo = decode_nibble(lo_b)?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn decode_nibble(b: u8) -> CoreResult<u8> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(CoreError::Crypto(format!("invalid hex digit: {}", b as char))),
    }
}

/// Compute lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    hex_encode(&digest)
}

/// Generate a fresh Ed25519 keypair as `(secret_key_bytes, public_key_bytes)`.
///
/// Uses `chacha20poly1305::aead::OsRng` via `ChaCha20Poly1305::generate_key` so
/// no extra RNG crate is added beyond the approved workspace dependencies.
pub fn generate_ed25519_keypair() -> ([u8; 32], [u8; 32]) {
    let key = ChaCha20Poly1305::generate_key(&mut OsRng);
    let secret: [u8; 32] = key.into();
    let signing = SigningKey::from_bytes(&secret);
    let verifying = signing.verifying_key();
    (secret, verifying.to_bytes())
}

/// Sign `message` using a 32-byte Ed25519 secret key and return lowercase hex signature.
pub fn sign_ed25519(secret_key: &[u8; 32], message: &[u8]) -> String {
    let signing = SigningKey::from_bytes(secret_key);
    let sig: Signature = signing.sign(message);
    hex_encode(&sig.to_bytes())
}

/// Verify a lowercase/uppercase hex Ed25519 signature against a hex public key and message.
pub fn verify_ed25519(public_key_hex: &str, message: &[u8], signature_hex: &str) -> CoreResult<()> {
    let pk_bytes = hex_decode(public_key_hex)?;
    let pk_arr: [u8; 32] = pk_bytes
        .try_into()
        .map_err(|_| CoreError::InvalidSignature("public key must be 32 bytes".into()))?;
    let sig_bytes = hex_decode(signature_hex)?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| CoreError::InvalidSignature("signature must be 64 bytes".into()))?;

    let verifying = VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| CoreError::InvalidSignature(format!("invalid public key: {e}")))?;
    let signature = Signature::from_bytes(&sig_arr);
    verifying
        .verify(message, &signature)
        .map_err(|e| CoreError::InvalidSignature(format!("verification failed: {e}")))
}

/// Authenticated encrypted envelope produced by [`LocalE2eCipher`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedBlob {
    pub algorithm: String,
    pub nonce_hex: String,
    pub ciphertext_hex: String,
}

/// Local end-to-end encryption helper powered by ChaCha20-Poly1305 AEAD.
pub struct LocalE2eCipher;

impl LocalE2eCipher {
    pub const ALGORITHM: &'static str = "chacha20poly1305";

    /// Generate a random 256-bit symmetric key.
    pub fn generate_key() -> [u8; 32] {
        let key = ChaCha20Poly1305::generate_key(&mut OsRng);
        key.into()
    }

    /// Encrypt `plaintext` with optional associated data (`aad`).
    pub fn encrypt(key: &[u8; 32], plaintext: &[u8], aad: &[u8]) -> CoreResult<EncryptedBlob> {
        let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
        let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);
        let ciphertext = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| CoreError::Crypto("encryption failed".into()))?;

        Ok(EncryptedBlob {
            algorithm: Self::ALGORITHM.to_string(),
            nonce_hex: hex_encode(nonce.as_slice()),
            ciphertext_hex: hex_encode(&ciphertext),
        })
    }

    /// Decrypt `blob` verifying the Poly1305 tag and associated data (`aad`).
    pub fn decrypt(key: &[u8; 32], blob: &EncryptedBlob, aad: &[u8]) -> CoreResult<Vec<u8>> {
        if blob.algorithm != Self::ALGORITHM {
            return Err(CoreError::Crypto(format!(
                "unsupported cipher algorithm: {}",
                blob.algorithm
            )));
        }
        let nonce_bytes = hex_decode(&blob.nonce_hex)?;
        if nonce_bytes.len() != 12 {
            return Err(CoreError::Crypto("nonce must be 12 bytes".into()));
        }
        let ciphertext = hex_decode(&blob.ciphertext_hex)?;

        let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
        let nonce = Nonce::from_slice(&nonce_bytes);
        cipher
            .decrypt(
                nonce,
                Payload {
                    msg: &ciphertext,
                    aad,
                },
            )
            .map_err(|_| CoreError::Crypto("decryption failed or authentication tag invalid".into()))
    }
}

/// Derive a deterministic 256-bit key from a passphrase and salt using
/// iterated SHA-256 stretching (dependency-free local helper).
pub fn derive_key_from_passphrase(passphrase: &str, salt: &[u8]) -> [u8; 32] {
    let mut state = [0u8; 32];
    let mut hasher = Sha256::new();
    hasher.update(salt);
    hasher.update(b"::formadeck-kdf-v1::");
    hasher.update(passphrase.as_bytes());
    state.copy_from_slice(&hasher.finalize());

    for round in 0u32..10_000 {
        let mut h = Sha256::new();
        h.update(state);
        h.update(salt);
        h.update(round.to_le_bytes());
        state.copy_from_slice(&h.finalize());
    }
    state
}
