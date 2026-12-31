//! Secret keys in files beside the database: the one for other services' secrets (`vault`) and the one
//! that signs notifications (`push`). Each is 32 random bytes, made the first time it is needed.
//! It is never logged or stored in the database, and never belongs in the repository
//! (`.coach-data/` is ignored).

use std::{fs, io::Write, path::Path};

use base64::{Engine, engine::general_purpose::STANDARD};
use chacha20poly1305::aead::{OsRng, rand_core::RngCore};

pub type Key = [u8; 32];

/// The key in the file. Without a file it is `None`, or with `create` a new one. Errors never
/// contain the key.
pub fn read(file: &Path, create: bool) -> Result<Option<Key>, String> {
    match fs::read_to_string(file) {
        Ok(text) => parse_key(&text).map(Some).ok_or_else(|| {
            format!(
                "The key file {} must hold 32 bytes, as base64 or 64 hex digits.",
                file.display()
            )
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && create => {
            let mut key = [0u8; 32];
            OsRng.fill_bytes(&mut key);
            if let Some(parent) = file.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Couldn't create the key file: {e}"))?;
            }
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(file)
                .map_err(|e| format!("Couldn't create the key file: {e}"))?;
            file.write_all(format!("{}\n", STANDARD.encode(key)).as_bytes())
                .map_err(|e| format!("Couldn't write the key file: {e}"))?;
            Ok(Some(key))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Couldn't read the key file: {error}")),
    }
}

pub fn parse_key(text: &str) -> Option<Key> {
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
    fn keys_parse_from_hex_or_base64() {
        assert_eq!(parse_key(&"ab".repeat(32)), Some([0xab; 32]));
        assert_eq!(parse_key(&STANDARD.encode([3u8; 32])), Some([3; 32]));
        assert_eq!(parse_key("too short"), None);
    }
}
