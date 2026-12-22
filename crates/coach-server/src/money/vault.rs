//! Budget tokens at rest. They are sealed with XChaCha20-Poly1305 under a subkey of the owner's
//! secret key:
//! - `COACH_SECRET_KEY`: 32 bytes as base64 or 64 hex digits; or else
//! - the key file `COACH_SECRET_KEY_FILE` (default `budget.key` beside the database). It is
//!   created with a fresh random key the first time a budget is connected.
//!
//! The key is never logged or stored in the database, and never belongs in the repository
//! (`.coach-data/` is ignored). Each sealed value is bound to its purpose, so an access token
//! can't be swapped in as a refresh token.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, AeadCore, KeyInit, OsRng, Payload, rand_core::RngCore},
};
use sha2::{Digest, Sha256};

const VERSION: &str = "v1.";
const NONCE_BYTES: usize = 24;

/// What a sealed value is for (the associated data).
#[derive(Clone, Copy)]
pub enum Purpose {
    AccessToken,
    RefreshToken,
    PkceVerifier,
}

impl Purpose {
    fn label(self) -> &'static [u8] {
        match self {
            Self::AccessToken => b"budget-connection/access-token",
            Self::RefreshToken => b"budget-connection/refresh-token",
            Self::PkceVerifier => b"budget-auth-request/pkce-verifier",
        }
    }
}

#[derive(Clone)]
pub struct Vault {
    cipher: XChaCha20Poly1305,
}

impl Vault {
    pub fn from_secret(secret: &[u8; 32]) -> Self {
        let subkey = Sha256::new()
            .chain_update(b"personal-coach/budget-tokens/v1")
            .chain_update(secret)
            .finalize();
        let cipher = XChaCha20Poly1305::new_from_slice(&subkey).expect("a 32-byte key");
        Self { cipher }
    }

    pub fn seal(&self, purpose: Purpose, plaintext: &str) -> String {
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let sealed = self
            .cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext.as_bytes(),
                    aad: purpose.label(),
                },
            )
            .expect("sealing in memory can't fail");
        let mut bytes = nonce.to_vec();
        bytes.extend(sealed);
        format!("{VERSION}{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    /// `None` when the value was sealed under another key or purpose, or was altered.
    pub fn open(&self, purpose: Purpose, sealed: &str) -> Option<String> {
        let bytes = URL_SAFE_NO_PAD.decode(sealed.strip_prefix(VERSION)?).ok()?;
        if bytes.len() <= NONCE_BYTES {
            return None;
        }
        let (nonce, ciphertext) = bytes.split_at(NONCE_BYTES);
        let plain = self
            .cipher
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: purpose.label(),
                },
            )
            .ok()?;
        String::from_utf8(plain).ok()
    }
}

/// `bytes` random bytes, base64url without padding (PKCE verifiers, `state`).
pub fn random_token(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buffer);
    URL_SAFE_NO_PAD.encode(buffer)
}

/// The PKCE `S256` challenge for a verifier.
pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Where the owner's key comes from.
#[derive(Clone, Debug)]
pub struct KeySource {
    env: Option<String>,
    file: PathBuf,
}

impl KeySource {
    pub fn from_env(db_path: &Path) -> Self {
        Self {
            env: std::env::var("COACH_SECRET_KEY")
                .ok()
                .filter(|key| !key.trim().is_empty()),
            file: std::env::var_os("COACH_SECRET_KEY_FILE")
                .map(PathBuf::from)
                .unwrap_or_else(|| db_path.with_file_name("budget.key")),
        }
    }

    #[cfg(test)]
    pub fn file(path: PathBuf) -> Self {
        Self {
            env: None,
            file: path,
        }
    }

    /// The vault, or `Ok(None)` when there is no key yet and `create` is false. `create` (only
    /// when connecting) writes a new random key file. Errors never contain the key.
    pub fn vault(&self, create: bool) -> Result<Option<Vault>, String> {
        if let Some(text) = &self.env {
            return parse_key(text)
                .map(|key| Some(Vault::from_secret(&key)))
                .ok_or_else(|| {
                    "COACH_SECRET_KEY must be 32 bytes, as base64 or 64 hex digits.".into()
                });
        }
        match fs::read_to_string(&self.file) {
            Ok(text) => parse_key(&text)
                .map(|key| Some(Vault::from_secret(&key)))
                .ok_or_else(|| {
                    format!(
                        "The key file {} must hold 32 bytes, as base64 or 64 hex digits.",
                        self.file.display()
                    )
                }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && create => {
                let mut key = [0u8; 32];
                OsRng.fill_bytes(&mut key);
                if let Some(parent) = self.file.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("Couldn't create the key file: {e}"))?;
                }
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&self.file)
                    .map_err(|e| format!("Couldn't create the key file: {e}"))?;
                file.write_all(format!("{}\n", STANDARD.encode(key)).as_bytes())
                    .map_err(|e| format!("Couldn't write the key file: {e}"))?;
                Ok(Some(Vault::from_secret(&key)))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("Couldn't read the key file: {error}")),
        }
    }
}

fn parse_key(text: &str) -> Option<[u8; 32]> {
    let text = text.trim();
    let bytes = if text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        (0..32)
            .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok())
            .collect::<Option<Vec<u8>>>()?
    } else {
        STANDARD.decode(text).ok()?
    };
    bytes.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_tokens_open_only_with_the_same_key_and_purpose() {
        let vault = Vault::from_secret(&[7; 32]);
        let sealed = vault.seal(Purpose::RefreshToken, "refresh-secret-1");
        assert!(sealed.starts_with("v1.") && !sealed.contains("refresh-secret-1"));
        assert_ne!(
            sealed,
            vault.seal(Purpose::RefreshToken, "refresh-secret-1"),
            "fresh nonce"
        );
        assert_eq!(
            vault.open(Purpose::RefreshToken, &sealed).as_deref(),
            Some("refresh-secret-1")
        );
        assert_eq!(
            vault.open(Purpose::AccessToken, &sealed),
            None,
            "bound to its purpose"
        );
        assert_eq!(
            Vault::from_secret(&[8; 32]).open(Purpose::RefreshToken, &sealed),
            None,
            "another key"
        );
        let mut tampered = sealed.clone().into_bytes();
        let last = tampered.len() - 1;
        tampered[last] = if tampered[last] == b'A' { b'B' } else { b'A' };
        assert_eq!(
            vault.open(Purpose::RefreshToken, &String::from_utf8(tampered).unwrap()),
            None
        );
    }

    #[test]
    fn keys_parse_from_hex_or_base64_and_the_file_is_made_only_when_connecting() {
        assert_eq!(parse_key(&"ab".repeat(32)), Some([0xab; 32]));
        assert_eq!(parse_key(&STANDARD.encode([3u8; 32])), Some([3; 32]));
        assert_eq!(parse_key("too short"), None);

        let dir = std::env::temp_dir().join(format!("coach-key-{}", uuid::Uuid::new_v4()));
        let source = KeySource::file(dir.join("budget.key"));
        assert!(source.vault(false).unwrap().is_none());
        let made = source.vault(true).unwrap().unwrap();
        let again = source.vault(false).unwrap().unwrap();
        let sealed = made.seal(Purpose::AccessToken, "a");
        assert_eq!(
            again.open(Purpose::AccessToken, &sealed).as_deref(),
            Some("a")
        );
        let error = KeySource {
            env: Some("not a key".into()),
            file: dir.join("unused"),
        }
        .vault(true)
        .err()
        .unwrap();
        assert!(!error.contains("not a key"), "errors never echo the key");
        let _ = fs::remove_dir_all(dir);
    }
}
