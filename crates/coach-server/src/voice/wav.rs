//! The one audio format `/v1/voice/transcribe` takes: a RIFF/WAVE file with 16-bit PCM,
//! one channel, 16 kHz, from 0.3 s to 30 s (what the web recorder produces). Everything is
//! checked before Hex sees a byte; nothing is decoded, resampled or written anywhere.

pub const SAMPLE_RATE: u32 = 16_000;
const BYTES_PER_SECOND: u32 = SAMPLE_RATE * 2;
/// 30 s of audio.
pub const MAX_DATA_BYTES: u32 = 30 * BYTES_PER_SECOND;
/// 0.3 s: shorter clips are discarded (Hex's own floor).
const MIN_DATA_BYTES: u32 = 3 * BYTES_PER_SECOND / 10;
/// The largest body accepted: 30 s plus room for header chunks.
pub const MAX_BODY_BYTES: usize = MAX_DATA_BYTES as usize + 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clip {
    pub duration_ms: u32,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Checks the header and the data length; the message says what to send instead.
pub fn check(bytes: &[u8]) -> Result<Clip, &'static str> {
    const WRONG: &str = "Send a WAV recording: 16-bit PCM, mono, 16 kHz.";
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(WRONG);
    }
    let mut at = 12;
    let mut format = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32_at(bytes, at + 4).ok_or(WRONG)? as usize;
        let body = at + 8;
        match id {
            b"fmt " => {
                let audio_format = u16_at(bytes, body).ok_or(WRONG)?;
                let channels = u16_at(bytes, body + 2).ok_or(WRONG)?;
                let rate = u32_at(bytes, body + 4).ok_or(WRONG)?;
                let bits = u16_at(bytes, body + 14).ok_or(WRONG)?;
                format = Some((audio_format, channels, rate, bits));
            }
            b"data" => {
                let Some((1, 1, SAMPLE_RATE, 16)) = format else {
                    return Err(WRONG);
                };
                let available = bytes.len() - body;
                if size != available || !size.is_multiple_of(2) {
                    return Err("The recording is cut off or padded. Record it again.");
                }
                let size = u32::try_from(size).map_err(|_| "Keep recordings to 30 seconds.")?;
                if size > MAX_DATA_BYTES {
                    return Err("Keep recordings to 30 seconds.");
                }
                if size < MIN_DATA_BYTES {
                    return Err("That was too short. Hold the mic a little longer.");
                }
                return Ok(Clip {
                    duration_ms: size * 1000 / BYTES_PER_SECOND,
                });
            }
            _ => {}
        }
        at = body.checked_add(size + size % 2).ok_or(WRONG)?;
    }
    Err(WRONG)
}

/// A WAV made in memory for tests: a tone (or silence at 0 Hz) of `seconds`.
#[cfg(test)]
pub fn generate(seconds: f64, rate: u32, channels: u16, bits: u16, tone_hz: f64) -> Vec<u8> {
    let frames = (seconds * f64::from(rate)).round() as u32;
    let block = channels * (bits / 8);
    let data_len = frames * u32::from(block);
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    out.extend_from_slice(&block.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for n in 0..frames {
        let t = f64::from(n) / f64::from(rate);
        let sample =
            (0.2 * (2.0 * std::f64::consts::PI * tone_hz * t).sin() * f64::from(i16::MAX)) as i16;
        for _ in 0..channels {
            if bits == 16 {
                out.extend_from_slice(&sample.to_le_bytes());
            } else {
                out.push((sample >> 8) as u8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_short_mono_16k_pcm16_wav_is_accepted() {
        assert_eq!(
            check(&generate(1.0, 16_000, 1, 16, 440.0)),
            Ok(Clip { duration_ms: 1000 })
        );
        assert_eq!(
            check(&generate(30.0, 16_000, 1, 16, 0.0)),
            Ok(Clip {
                duration_ms: 30_000
            })
        );
        let wrong = "Send a WAV recording: 16-bit PCM, mono, 16 kHz.";
        assert_eq!(
            check(&generate(1.0, 48_000, 2, 16, 440.0)),
            Err(wrong),
            "stereo 48 kHz"
        );
        assert_eq!(
            check(&generate(1.0, 16_000, 1, 8, 440.0)),
            Err(wrong),
            "8-bit"
        );
        assert_eq!(check(b"not a riff file at all"), Err(wrong));
        assert_eq!(
            check(&generate(30.5, 16_000, 1, 16, 0.0)),
            Err("Keep recordings to 30 seconds.")
        );
        assert_eq!(
            check(&generate(0.2, 16_000, 1, 16, 0.0)),
            Err("That was too short. Hold the mic a little longer.")
        );
        let mut truncated = generate(1.0, 16_000, 1, 16, 440.0);
        truncated.truncate(truncated.len() - 100);
        assert_eq!(
            check(&truncated),
            Err("The recording is cut off or padded. Record it again.")
        );
        let header_only = &generate(1.0, 16_000, 1, 16, 0.0)[..30];
        assert_eq!(check(header_only), Err(wrong));
    }
}
