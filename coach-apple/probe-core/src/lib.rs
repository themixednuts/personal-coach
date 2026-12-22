//! The Rust half of the signing test app. It calls the real `coach-core`, so a pass on the
//! phone means the shared core builds for iOS and answers through UniFFI.

uniffi::setup_scaffolding!();

#[derive(Debug, PartialEq, Eq, uniffi::Error)]
pub enum ProbeError {
    NotDigits { input: String },
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotDigits { input } => write!(f, "\"{input}\" is not all digits"),
        }
    }
}

impl std::error::Error for ProbeError {}

/// The last digit of a retail barcode, worked out by `coach-core` from the digits before it.
#[uniffi::export]
pub fn barcode_check_digit(body: String) -> Result<u8, ProbeError> {
    coach_core::barcode::check_digit(&body).ok_or(ProbeError::NotDigits { input: body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_the_code_the_app_checks() {
        assert_eq!(barcode_check_digit("03600029145".into()), Ok(2));
    }

    #[test]
    fn reports_bad_input() {
        let error = barcode_check_digit("12x".into()).unwrap_err();
        assert_eq!(error.to_string(), "\"12x\" is not all digits");
    }
}
