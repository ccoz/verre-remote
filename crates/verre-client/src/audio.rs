use base64::{engine::general_purpose::STANDARD, Engine};

use crate::error::{ClientError, Result};

const SAMPLE_RATE: u32 = 16_000;
const CHANNELS: u16 = 1;
const BITS_PER_SAMPLE: u16 = 16;
const MAX_WAV_BYTES: usize = 20 * 1024 * 1024;

/// Wraps signed 16-bit little-endian mono 16 kHz PCM samples in a standard RIFF WAV container.
pub fn encode_pcm16_mono_16khz_wav(samples: &[i16]) -> Result<Vec<u8>> {
    if samples.is_empty() {
        return Err(ClientError::Protocol("audio recording is empty".into()));
    }
    let data_bytes = samples
        .len()
        .checked_mul(2)
        .ok_or_else(|| ClientError::Protocol("audio recording is too large".into()))?;
    if data_bytes + 44 > MAX_WAV_BYTES {
        return Err(ClientError::Protocol(
            "audio recording exceeds size cap".into(),
        ));
    }

    let data_len = data_bytes as u32;
    let riff_len = 36u32.saturating_add(data_len);
    let byte_rate = SAMPLE_RATE * u32::from(CHANNELS) * u32::from(BITS_PER_SAMPLE / 8);
    let block_align = CHANNELS * (BITS_PER_SAMPLE / 8);

    let mut out = Vec::with_capacity(44 + data_bytes);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_len.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&CHANNELS.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    Ok(out)
}

/// Encodes PCM16 little-endian bytes (as captured by Android AudioRecord) into a base64 WAV payload.
pub fn encode_pcm16_le_bytes_to_wav_base64(pcm_le_bytes: &[u8]) -> Result<String> {
    if pcm_le_bytes.is_empty() || !pcm_le_bytes.len().is_multiple_of(2) {
        return Err(ClientError::Protocol(
            "PCM16 byte stream must be non-empty and even-length".into(),
        ));
    }
    let samples: Vec<i16> = pcm_le_bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| i16::from_le_bytes(*chunk))
        .collect();
    let wav = encode_pcm16_mono_16khz_wav(&samples)?;
    Ok(STANDARD.encode(wav))
}

pub fn encode_wav_base64(wav_bytes: &[u8]) -> Result<String> {
    if wav_bytes.len() < 44 || &wav_bytes[0..4] != b"RIFF" || &wav_bytes[8..12] != b"WAVE" {
        return Err(ClientError::Protocol("invalid WAV header".into()));
    }
    if wav_bytes.len() > MAX_WAV_BYTES {
        return Err(ClientError::Protocol(
            "audio recording exceeds size cap".into(),
        ));
    }
    Ok(STANDARD.encode(wav_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_wav_header() {
        let wav = encode_pcm16_mono_16khz_wav(&[0, 1000, -1000, 32767]).unwrap();
        assert_eq!(wav.len(), 44 + 8);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 8);
        assert!(encode_wav_base64(&wav).is_ok());
    }
}
