//! Paired devices: the wire contract between coach-server and the iPhone, Watch and Windows
//! apps. The owner creates a short-lived code in Settings, and the device exchanges it once
//! for its own bearer token. The apps that send Apple Health data can't do that exchange, so the
//! owner creates a key directly and pastes it in; it can only add Apple Health data. A widget's key
//! is made the same way and can only read what the widget shows (`glance`).
//!
//! `Debug` never prints a code or a token.

use std::fmt;

use serde::{Deserialize, Serialize};

/// `code` of a 401 from coach-server itself: the caller has no valid credential (for a device,
/// its token was revoked). Other 401s, such as an expired budget sign-in, carry another code.
pub const UNAUTHORIZED: &str = "unauthorized";
/// `code` of the 403 for a pairing code that is wrong, used, expired or locked.
pub const PAIRING_CODE_INVALID: &str = "pairingCodeInvalid";

/// Characters in a pairing code, without the separator. Crockford base32: 50 bits.
pub const PAIRING_CODE_LEN: usize = 10;
pub const PAIRING_CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Platform {
    Iphone,
    Watch,
    Windows,
    /// Not a paired device but a key for whatever sends Apple Health data: it adds that and
    /// nothing else.
    AppleHealth,
    /// Not a paired device either but a widget's key: it reads what the widget shows and nothing
    /// else.
    Widget,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Iphone => "iphone",
            Self::Watch => "watch",
            Self::Windows => "windows",
            Self::AppleHealth => "appleHealth",
            Self::Widget => "widget",
        }
    }

    /// Whether the owner makes it a key, instead of pairing it with a code.
    pub fn has_key(self) -> bool {
        matches!(self, Self::AppleHealth | Self::Widget)
    }

    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::Iphone,
            Self::Watch,
            Self::Windows,
            Self::AppleHealth,
            Self::Widget,
        ]
        .into_iter()
        .find(|platform| platform.as_str() == value)
    }
}

/// A new pairing code, shown once in Settings (as text and in a QR code).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCode {
    /// `XXXXX-XXXXX`.
    pub code: String,
    pub expires_at: String,
}

impl fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingCode")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PairRequest {
    pub code: String,
    /// What Settings shows for the device ("My iPhone").
    pub name: String,
    pub platform: Platform,
}

impl fmt::Debug for PairRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairRequest")
            .field("platform", &self.platform)
            .finish_non_exhaustive()
    }
}

/// The answer to a successful pairing: the only time the token is ever sent.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paired {
    pub token: String,
    pub device: Device,
}

impl fmt::Debug for Paired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Paired")
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    pub paired_at: String,
    /// To the minute; `null` until the device makes its first request.
    pub last_used_at: Option<String>,
}

/// The code as generated, from what a person typed or a QR code held: upper case, no spaces or
/// hyphens, and Crockford's look-alikes (O is 0; I and L are 1). `None` when it can't be a code.
pub fn normalize_pairing_code(text: &str) -> Option<String> {
    let mut code = String::with_capacity(PAIRING_CODE_LEN);
    for c in text.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if code.len() == PAIRING_CODE_LEN || !PAIRING_CODE_ALPHABET.contains(&u8::try_from(c).ok()?)
        {
            return None;
        }
        code.push(c);
    }
    (code.len() == PAIRING_CODE_LEN).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_read_the_same_however_they_are_typed() {
        let code = Some("01AB1C0DEF".to_owned());
        assert_eq!(normalize_pairing_code("01AB1-C0DEF"), code);
        assert_eq!(normalize_pairing_code(" olab lcodef "), code);
        assert_eq!(normalize_pairing_code("01AB1-C0DE"), None);
        assert_eq!(normalize_pairing_code("01AB1-C0DEFG"), None);
        assert_eq!(normalize_pairing_code("01AB1-C0DEU"), None);
        assert_eq!(normalize_pairing_code("01AB1-C0DEé"), None);
        assert_eq!(normalize_pairing_code(""), None);
    }

    #[test]
    fn debug_output_holds_no_secret() {
        let device = Device {
            id: "d".into(),
            name: "Phone".into(),
            platform: Platform::Iphone,
            paired_at: "2026-12-22T00:00:00.000Z".into(),
            last_used_at: None,
        };
        let paired = Paired {
            token: "SECRET".into(),
            device,
        };
        let request = PairRequest {
            code: "SECRET".into(),
            name: "Phone".into(),
            platform: Platform::Watch,
        };
        let code = PairingCode {
            code: "SECRET".into(),
            expires_at: "2026-12-22T00:10:00.000Z".into(),
        };
        assert!(!format!("{paired:?}{request:?}{code:?}").contains("SECRET"));
    }
}
