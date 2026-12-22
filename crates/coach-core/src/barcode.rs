//! Retail barcode normalisation. Linear codes (UPC-A, UPC-E, EAN-8, EAN-13, GTIN-14) and GS1
//! data carriers (element strings from DataMatrix or QR, GS1 Digital Link URIs) all reduce to
//! one GTIN-14 key, so the same product scanned different ways shares one cache row.

use std::fmt;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

/// FNC1 is transmitted as ASCII group separator between variable-length GS1 fields.
const GS: char = '\u{1d}';

/// A 14-digit GTIN with a valid check digit. Shorter GTINs are left-padded with zeros.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct Gtin(String);

impl Gtin {
    /// Accepts 8, 12, 13 or 14 digits with a valid GS1 check digit.
    pub fn from_digits(digits: &str) -> Result<Self, BarcodeError> {
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(BarcodeError::Unreadable);
        }
        if !matches!(digits.len(), 8 | 12 | 13 | 14) {
            return Err(BarcodeError::Length);
        }
        if digits.bytes().all(|b| b == b'0') {
            return Err(BarcodeError::Unreadable);
        }
        let (body, check) = digits.split_at(digits.len() - 1);
        if check_digit(body) != Some(check.as_bytes()[0] - b'0') {
            return Err(BarcodeError::CheckDigit);
        }
        Ok(Self(format!("{digits:0>14}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The code as Open Food Facts keys it: leading zeros dropped, then padded to 8 or 13
    /// digits (see OFF's barcode normalisation reference).
    pub fn off_code(&self) -> String {
        let trimmed = self.0.trim_start_matches('0');
        match trimmed.len() {
            0..=8 => format!("{trimmed:0>8}"),
            9..=13 => format!("{trimmed:0>13}"),
            _ => trimmed.to_owned(),
        }
    }

    /// The 12-digit UPC-A form, when the GTIN has one.
    pub fn upc_a(&self) -> Option<&str> {
        self.0.strip_prefix("00")
    }

    /// The 13-digit EAN-13 form, when the GTIN has one.
    pub fn ean13(&self) -> Option<&str> {
        self.0.strip_prefix('0')
    }
}

impl fmt::Display for Gtin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// GS1 mod-10 check digit for the digits before the check position.
pub fn check_digit(body: &str) -> Option<u8> {
    let mut sum = 0u32;
    for (i, b) in body.bytes().rev().enumerate() {
        if !b.is_ascii_digit() {
            return None;
        }
        let digit = u32::from(b - b'0');
        sum += if i % 2 == 0 { digit * 3 } else { digit };
    }
    u8::try_from((10 - sum % 10) % 10).ok()
}

/// Expands an 8-digit UPC-E code (number system, six digits, check) to its 12-digit UPC-A
/// form. The check digit is carried over unchanged so the caller can validate it.
pub fn expand_upc_e(code: &str) -> Option<String> {
    let d = code.as_bytes();
    if d.len() != 8 || !d.iter().all(u8::is_ascii_digit) || !matches!(d[0], b'0' | b'1') {
        return None;
    }
    let s = |range: std::ops::Range<usize>| &code[range];
    let middle = match d[6] {
        b'0'..=b'2' => format!("{}{}0000{}", s(1..3), s(6..7), s(3..6)),
        b'3' => format!("{}00000{}", s(1..4), s(4..6)),
        b'4' => format!("{}00000{}", s(1..5), s(5..6)),
        _ => format!("{}0000{}", s(1..6), s(6..7)),
    };
    Some(format!("{}{middle}{}", s(0..1), s(7..8)))
}

/// What the scanner reported, using the `BarcodeDetector` format names. Only used to settle
/// 8-digit codes, which can be either EAN-8 or UPC-E.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Symbology {
    #[serde(rename = "ean_13", alias = "ean13")]
    Ean13,
    #[serde(rename = "ean_8", alias = "ean8")]
    Ean8,
    #[serde(rename = "upc_a", alias = "upcA")]
    UpcA,
    #[serde(rename = "upc_e", alias = "upcE")]
    UpcE,
    #[serde(rename = "itf", alias = "itf14")]
    Itf,
    #[serde(rename = "qr_code", alias = "qr")]
    QrCode,
    #[serde(rename = "data_matrix", alias = "dataMatrix")]
    DataMatrix,
    #[serde(rename = "code_128", alias = "code128")]
    Code128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CodeFormat {
    UpcA,
    UpcE,
    Ean8,
    Ean13,
    Gtin14,
    Gs1ElementString,
    Gs1DigitalLink,
}

/// A normalised scan. Dates and batch only come from GS1 element strings or Digital Links.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    pub gtin: Gtin,
    pub format: CodeFormat,
    /// GS1 AI (17), expiration date.
    pub expires_on: Option<Date>,
    /// GS1 AI (15), best before date.
    pub best_before: Option<Date>,
    /// GS1 AI (10), batch or lot number.
    pub batch: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarcodeError {
    Empty,
    Unreadable,
    Length,
    CheckDigit,
    NoGtin,
    Date,
}

impl BarcodeError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "Scan or enter a barcode.",
            Self::Unreadable => "That isn't a product barcode.",
            Self::Length => "Product barcodes have 8, 12, 13 or 14 digits.",
            Self::CheckDigit => "That barcode's check digit doesn't match. Scan it again.",
            Self::NoGtin => "That code doesn't contain a product number (GTIN).",
            Self::Date => "That code has a date that doesn't exist.",
        }
    }
}

impl fmt::Display for BarcodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for BarcodeError {}

/// Normalises decoded barcode text. `today` resolves the century of GS1 six-digit dates.
pub fn parse_scan(
    raw: &str,
    symbology: Option<Symbology>,
    today: Date,
) -> Result<Scan, BarcodeError> {
    let text = raw.trim_matches([' ', '\t', '\r', '\n', GS]);
    if text.is_empty() {
        return Err(BarcodeError::Empty);
    }
    // AIM symbology identifiers: `]C1` GS1-128, `]d2` GS1 DataMatrix, `]Q3` GS1 QR, `]e0` DataBar.
    let (text, gs1_identifier) = match text.strip_prefix(']') {
        Some(rest) if rest.len() >= 2 && rest.is_char_boundary(2) => {
            let (id, rest) = rest.split_at(2);
            (rest, matches!(id, "C1" | "d2" | "Q3" | "e0"))
        }
        _ => (text, false),
    };
    let lower = text.get(..8).unwrap_or(text).to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return digital_link(text, today);
    }
    if text.starts_with('(') {
        return build_scan(bracketed(text)?, CodeFormat::Gs1ElementString, today);
    }
    let digits_only = text.bytes().all(|b| b.is_ascii_digit());
    if gs1_identifier
        || text.contains(GS)
        || (digits_only && text.len() > 14 && text.starts_with("01"))
    {
        return build_scan(element_string(text)?, CodeFormat::Gs1ElementString, today);
    }
    let digits: String = text.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
    let (gtin, format) = linear(&digits, symbology)?;
    Ok(Scan {
        gtin,
        format,
        expires_on: None,
        best_before: None,
        batch: None,
    })
}

fn linear(digits: &str, symbology: Option<Symbology>) -> Result<(Gtin, CodeFormat), BarcodeError> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BarcodeError::Unreadable);
    }
    let upc_e = || {
        expand_upc_e(digits)
            .ok_or(BarcodeError::Unreadable)
            .and_then(|upc_a| Gtin::from_digits(&upc_a))
            .map(|gtin| (gtin, CodeFormat::UpcE))
    };
    match digits.len() {
        8 => match symbology {
            Some(Symbology::UpcE) => upc_e(),
            Some(Symbology::Ean8) => Gtin::from_digits(digits).map(|gtin| (gtin, CodeFormat::Ean8)),
            // Without a hint, a valid EAN-8 wins; otherwise try it as UPC-E.
            _ => Gtin::from_digits(digits)
                .map(|gtin| (gtin, CodeFormat::Ean8))
                .or_else(|error| upc_e().map_err(|_| error)),
        },
        12 => Gtin::from_digits(digits).map(|gtin| (gtin, CodeFormat::UpcA)),
        13 => Gtin::from_digits(digits).map(|gtin| (gtin, CodeFormat::Ean13)),
        14 => Gtin::from_digits(digits).map(|gtin| (gtin, CodeFormat::Gtin14)),
        _ => Err(BarcodeError::Length),
    }
}

enum Spec {
    Fixed(usize),
    Variable(usize),
}

/// Application identifiers we can step over in an unbracketed element string. Parsing stops at
/// the first unknown AI; everything read before it is kept.
fn ai_spec(rest: &str) -> Option<(usize, Spec)> {
    let ai = rest.get(..2)?;
    if !ai.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(match ai {
        "00" => (2, Spec::Fixed(18)),
        "01" | "02" => (2, Spec::Fixed(14)),
        "11" | "12" | "13" | "15" | "16" | "17" => (2, Spec::Fixed(6)),
        "20" => (2, Spec::Fixed(2)),
        "10" | "21" | "22" => (2, Spec::Variable(20)),
        "30" | "37" => (2, Spec::Variable(8)),
        "31" | "32" | "33" | "34" | "35" | "36" => (4, Spec::Fixed(6)),
        "41" => (3, Spec::Fixed(13)),
        "24" | "25" => (3, Spec::Variable(30)),
        "70" => match rest.get(..4)? {
            "7003" => (4, Spec::Fixed(10)),
            "7006" => (4, Spec::Fixed(6)),
            _ => return None,
        },
        _ if ai.as_bytes()[0] == b'9' => (2, Spec::Variable(90)),
        _ => return None,
    })
}

fn element_string(text: &str) -> Result<Vec<(String, String)>, BarcodeError> {
    let mut fields = Vec::new();
    let mut rest = text.trim_start_matches(GS);
    while !rest.is_empty() {
        let Some((ai_len, spec)) = ai_spec(rest) else {
            break;
        };
        let ai = rest[..ai_len].to_owned();
        rest = &rest[ai_len..];
        let value = match spec {
            Spec::Fixed(len) => {
                let value = rest.get(..len).ok_or(BarcodeError::Unreadable)?;
                if !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(BarcodeError::Unreadable);
                }
                rest = &rest[len..];
                value
            }
            Spec::Variable(max) => {
                let end = rest.find(GS).unwrap_or(rest.len());
                let value = &rest[..end];
                if value.chars().count() > max {
                    return Err(BarcodeError::Unreadable);
                }
                rest = &rest[end..];
                value
            }
        };
        fields.push((ai, value.to_owned()));
        rest = rest.trim_start_matches(GS);
    }
    Ok(fields)
}

/// Human-readable form: `(01)09506000134352(17)251231(10)ABC`.
fn bracketed(text: &str) -> Result<Vec<(String, String)>, BarcodeError> {
    text.split('(')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (ai, value) = part.split_once(')').ok_or(BarcodeError::Unreadable)?;
            let ai = ai.trim();
            if !(2..=4).contains(&ai.len()) || !ai.bytes().all(|b| b.is_ascii_digit()) {
                return Err(BarcodeError::Unreadable);
            }
            Ok((ai.to_owned(), value.trim_matches([' ', GS]).to_owned()))
        })
        .collect()
}

/// `https://id.gs1.org/01/09506000134352/10/ABC?17=251231`. The primary key may sit after any
/// path prefix the brand chose; short names (`gtin`, `lot`, `exp`) from Digital Link 1.0 work too.
fn digital_link(url: &str, today: Date) -> Result<Scan, BarcodeError> {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let without_fragment = after_scheme.split('#').next().unwrap_or_default();
    let (path, query) = without_fragment
        .split_once('?')
        .unwrap_or((without_fragment, ""));
    let segments: Vec<&str> = path
        .split('/')
        .skip(1)
        .filter(|segment| !segment.is_empty())
        .collect();
    let start = segments
        .iter()
        .position(|segment| matches!(*segment, "01" | "gtin"))
        .ok_or(BarcodeError::NoGtin)?;
    let gtin = segments.get(start + 1).ok_or(BarcodeError::NoGtin)?;
    let mut fields = vec![("01".to_owned(), percent_decode(gtin))];
    for pair in segments[start + 2..].chunks(2) {
        if let [key, value] = pair {
            let key = match *key {
                "lot" => "10",
                "ser" => "21",
                "cpv" => "22",
                other => other,
            };
            fields.push((key.to_owned(), percent_decode(value)));
        }
    }
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = match key {
            "exp" => "17",
            "bbd" => "15",
            "lot" => "10",
            other => other,
        };
        fields.push((key.to_owned(), percent_decode(value)));
    }
    build_scan(fields, CodeFormat::Gs1DigitalLink, today)
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn build_scan(
    fields: Vec<(String, String)>,
    format: CodeFormat,
    today: Date,
) -> Result<Scan, BarcodeError> {
    let field = |ai: &str| {
        fields
            .iter()
            .find(|(key, _)| key == ai)
            .map(|(_, value)| value.as_str())
    };
    let gtin_text = field("01").ok_or(BarcodeError::NoGtin)?;
    let gtin = match format {
        // Element strings always carry 14 digits; Digital Links may use GTIN-8/12/13.
        CodeFormat::Gs1ElementString if gtin_text.len() != 14 => return Err(BarcodeError::Length),
        _ => Gtin::from_digits(gtin_text)?,
    };
    let date = |ai| field(ai).map(|value| gs1_date(value, today)).transpose();
    let batch = field("10")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .map(|value| {
            if value.chars().count() > 20 || value.chars().any(char::is_control) {
                Err(BarcodeError::Unreadable)
            } else {
                Ok(value)
            }
        })
        .transpose()?;
    Ok(Scan {
        gtin,
        format,
        expires_on: date("17")?,
        best_before: date("15")?,
        batch,
    })
}

/// GS1 YYMMDD. The century follows GS1 General Specifications §7.12 (a sliding window of 49
/// years back and 50 forward from today); a day of `00` means the last day of the month.
fn gs1_date(value: &str, today: Date) -> Result<Date, BarcodeError> {
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BarcodeError::Date);
    }
    let part = |range: std::ops::Range<usize>| value[range].parse::<i16>().unwrap_or_default();
    let (yy, month, day) = (part(0..2), part(2..4), part(4..6));
    let current = today.year();
    let century = current - current.rem_euclid(100);
    let year = match yy - current.rem_euclid(100) {
        diff if diff >= 51 => century - 100 + yy,
        diff if diff <= -50 => century + 100 + yy,
        _ => century + yy,
    };
    let month = i8::try_from(month).map_err(|_| BarcodeError::Date)?;
    if day == 0 {
        return Date::new(year, month, 1)
            .map(|date| date.last_of_month())
            .map_err(|_| BarcodeError::Date);
    }
    let day = i8::try_from(day).map_err(|_| BarcodeError::Date)?;
    Date::new(year, month, day).map_err(|_| BarcodeError::Date)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> Date {
        Date::new(2026, 12, 2).unwrap()
    }

    fn scan(raw: &str) -> Result<Scan, BarcodeError> {
        parse_scan(raw, None, today())
    }

    fn gtin(raw: &str) -> String {
        scan(raw).unwrap().gtin.as_str().to_owned()
    }

    #[test]
    fn check_digits_follow_gs1_mod_10() {
        assert_eq!(check_digit("400638133393"), Some(1));
        assert_eq!(check_digit("03600029145"), Some(2));
        assert_eq!(check_digit("9638507"), Some(4));
        assert_eq!(check_digit("0950600013435"), Some(2));
        assert_eq!(check_digit("12a"), None);
    }

    #[test]
    fn linear_codes_share_one_gtin_14_key() {
        assert_eq!(gtin("036000291452"), "00036000291452");
        assert_eq!(gtin("0036000291452"), "00036000291452");
        assert_eq!(gtin("00036000291452"), "00036000291452");
        assert_eq!(gtin(" 0 36000 29145 2 "), "00036000291452");
        assert_eq!(gtin("4006381333931"), "04006381333931");
        assert_eq!(gtin("96385074"), "00000096385074");
        assert_eq!(scan("96385074").unwrap().format, CodeFormat::Ean8);
        assert_eq!(scan("036000291452").unwrap().format, CodeFormat::UpcA);
        assert_eq!(scan("4006381333931").unwrap().format, CodeFormat::Ean13);

        assert_eq!(scan("036000291453"), Err(BarcodeError::CheckDigit));
        assert_eq!(scan("4006381333932"), Err(BarcodeError::CheckDigit));
        assert_eq!(scan("12345"), Err(BarcodeError::Length));
        assert_eq!(scan("00000000"), Err(BarcodeError::Unreadable));
        assert_eq!(scan("hello"), Err(BarcodeError::Unreadable));
        assert_eq!(scan("   "), Err(BarcodeError::Empty));
    }

    #[test]
    fn upc_e_expands_to_upc_a() {
        assert_eq!(expand_upc_e("04252614").as_deref(), Some("042100005264"));
        assert_eq!(expand_upc_e("01234505").as_deref(), Some("012000003455"));
        assert_eq!(expand_upc_e("01234531").as_deref(), Some("012300000451"));
        assert_eq!(expand_upc_e("01234543").as_deref(), Some("012340000053"));
        assert_eq!(expand_upc_e("01234565").as_deref(), Some("012345000065"));
        assert_eq!(
            expand_upc_e("21234565"),
            None,
            "number system must be 0 or 1"
        );

        let upc_e = scan("04252614").unwrap();
        assert_eq!(upc_e.format, CodeFormat::UpcE);
        assert_eq!(upc_e.gtin.as_str(), "00042100005264");
        assert_eq!(upc_e.gtin.upc_a(), Some("042100005264"));

        // "01234565" is both a valid EAN-8 and a valid UPC-E; the scanner's hint decides.
        assert_eq!(scan("01234565").unwrap().format, CodeFormat::Ean8);
        let hinted = parse_scan("01234565", Some(Symbology::UpcE), today()).unwrap();
        assert_eq!(hinted.gtin.as_str(), "00012345000065");
        assert_eq!(
            parse_scan("04252615", Some(Symbology::UpcE), today()),
            Err(BarcodeError::CheckDigit)
        );
    }

    #[test]
    fn source_forms_match_how_each_database_keys_codes() {
        let upc = Gtin::from_digits("036000291452").unwrap();
        assert_eq!(upc.off_code(), "0036000291452");
        assert_eq!(upc.ean13(), Some("0036000291452"));
        let ean8 = Gtin::from_digits("96385074").unwrap();
        assert_eq!(ean8.off_code(), "96385074");
        let ean13 = Gtin::from_digits("4006381333931").unwrap();
        assert_eq!(ean13.off_code(), "4006381333931");
        assert_eq!(ean13.upc_a(), None);
    }

    #[test]
    fn gs1_element_strings_carry_gtin_dates_and_batch() {
        // GS1 DataMatrix: fixed-length (01)(17)(15), then FNC1-terminated (10) and (21).
        let raw = "]d201095060001343521725123115260100\u{1d}10LOT7\u{1d}2112345";
        let parsed = scan(raw).unwrap();
        assert_eq!(parsed.format, CodeFormat::Gs1ElementString);
        assert_eq!(parsed.gtin.as_str(), "09506000134352");
        assert_eq!(parsed.expires_on, Some(Date::new(2025, 12, 31).unwrap()));
        assert_eq!(parsed.best_before, Some(Date::new(2026, 1, 31).unwrap()));
        assert_eq!(parsed.batch.as_deref(), Some("LOT7"));

        let bracketed = scan("(01)09506000134352(17)280229(10)ABC123").unwrap();
        assert_eq!(bracketed.expires_on, Some(Date::new(2028, 2, 29).unwrap()));
        assert_eq!(bracketed.batch.as_deref(), Some("ABC123"));
        assert_eq!(
            scan("(01)09506000134352(17)290229"),
            Err(BarcodeError::Date),
            "2029 is not a leap year"
        );

        let no_identifier = scan("010950600013435217270615").unwrap();
        assert_eq!(
            no_identifier.expires_on,
            Some(Date::new(2027, 6, 15).unwrap())
        );

        assert_eq!(
            scan("(01)09506000134352(17)271340"),
            Err(BarcodeError::Date)
        );
        assert_eq!(scan("(01)09506000134353"), Err(BarcodeError::CheckDigit));
        assert_eq!(scan("(17)270615(10)A"), Err(BarcodeError::NoGtin));
    }

    #[test]
    fn gs1_dates_use_the_sliding_century_window() {
        assert_eq!(
            gs1_date("760101", today()),
            Ok(Date::new(2076, 1, 1).unwrap())
        );
        assert_eq!(
            gs1_date("770101", today()),
            Ok(Date::new(1977, 1, 1).unwrap())
        );
        assert_eq!(
            gs1_date("240200", today()),
            Ok(Date::new(2024, 2, 29).unwrap())
        );
        assert_eq!(gs1_date("250230", today()), Err(BarcodeError::Date));
        assert_eq!(
            parse_scan("(01)09506000134352(17)280229", None, today())
                .unwrap()
                .expires_on,
            Some(Date::new(2028, 2, 29).unwrap())
        );
    }

    #[test]
    fn gs1_digital_links_resolve_like_element_strings() {
        let link =
            scan("https://id.gs1.org/01/09506000134352/10/AB%2F12?17=270615&15=270601").unwrap();
        assert_eq!(link.format, CodeFormat::Gs1DigitalLink);
        assert_eq!(link.gtin.as_str(), "09506000134352");
        assert_eq!(link.batch.as_deref(), Some("AB/12"));
        assert_eq!(link.expires_on, Some(Date::new(2027, 6, 15).unwrap()));
        assert_eq!(link.best_before, Some(Date::new(2027, 6, 1).unwrap()));

        let branded = scan("HTTPS://example.com/products/01/036000291452?lang=en#top").unwrap();
        assert_eq!(branded.gtin.as_str(), "00036000291452");
        assert_eq!(branded.expires_on, None);

        let short_names = scan("https://example.com/gtin/9506000134352/lot/X1?exp=270700").unwrap();
        assert_eq!(short_names.batch.as_deref(), Some("X1"));
        assert_eq!(
            short_names.expires_on,
            Some(Date::new(2027, 7, 31).unwrap())
        );

        assert_eq!(scan("https://example.com/about"), Err(BarcodeError::NoGtin));
        assert_eq!(
            scan("https://id.gs1.org/01/09506000134353"),
            Err(BarcodeError::CheckDigit)
        );
    }
}
