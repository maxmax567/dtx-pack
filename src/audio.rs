use anyhow::{anyhow, bail, Context, Result};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// Recognize common audio containers/codecs without decoding them.
pub fn validate_audio(data: &[u8]) -> Result<()> {
    let is_riff_wave = data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WAVE";
    let is_rf64_wave = data.len() >= 12 && &data[..4] == b"RF64" && &data[8..12] == b"WAVE";
    let is_aiff = data.len() >= 12
        && &data[..4] == b"FORM"
        && (&data[8..12] == b"AIFF" || &data[8..12] == b"AIFC");
    let is_flac = data.starts_with(b"fLaC");
    let is_mp3 =
        data.starts_with(b"ID3") || (data.len() >= 2 && data[0] == 0xff && data[1] & 0xe0 == 0xe0);
    let is_aac_adts = data.len() >= 7 && data[0] == 0xff && data[1] & 0xf6 == 0xf0;
    let ogg_prefix = &data[..data.len().min(65_536)];
    let is_ogg_audio = data.starts_with(b"OggS")
        && (ogg_prefix
            .windows(8)
            .any(|window| window == b"OpusHead" || window == b"Speex   ")
            || ogg_prefix.windows(7).any(|window| window == b"\x01vorbis")
            || ogg_prefix.windows(5).any(|window| window == b"\x7fFLAC"));
    let is_m4a = has_audio_mp4_brand(data);

    if is_riff_wave
        || is_rf64_wave
        || is_aiff
        || is_flac
        || is_mp3
        || is_aac_adts
        || is_ogg_audio
        || is_m4a
    {
        Ok(())
    } else {
        bail!("Nitrogen u Oxygen requieren un audio reconocido: WAV, AIFF, FLAC, MP3, AAC, Ogg/Opus o M4A")
    }
}

fn has_audio_mp4_brand(data: &[u8]) -> bool {
    let prefix = &data[..data.len().min(65_536)];
    for (offset, marker) in prefix.windows(4).enumerate() {
        if marker != b"ftyp" || offset < 4 {
            continue;
        }
        let box_start = offset - 4;
        let size = u32::from_be_bytes(prefix[box_start..offset].try_into().unwrap()) as usize;
        let brand_start = offset + 4;
        let box_end = if size == 0 {
            prefix.len()
        } else {
            box_start.saturating_add(size).min(prefix.len())
        };
        if box_end < brand_start + 4 {
            continue;
        }
        let brands = &prefix[brand_start..box_end];
        if brands
            .chunks_exact(4)
            .any(|brand| matches!(brand, b"M4A " | b"M4B " | b"M4P " | b"F4A " | b"F4B "))
        {
            return true;
        }
    }
    false
}

/// Re-encode an audio stream to lossy Opus in an Ogg container.
/// `bitrate_kbps` controls the target bitrate from 32 to 256 kbit/s.
pub fn encode_lossy_opus(data: &[u8], bitrate_kbps: u16) -> Result<Vec<u8>> {
    if !(32..=256).contains(&bitrate_kbps) {
        bail!("El bitrate Oxygen debe estar entre 32 y 256 kbit/s");
    }
    validate_audio(data)?;

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let output_path =
        std::env::temp_dir().join(format!("dtx-oxygen-{}-{nonce}.opus", std::process::id()));
    let _cleanup = TempOutput(output_path.clone());
    let bitrate_arg = format!("{bitrate_kbps}k");
    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-i",
            "pipe:0",
            "-map",
            "0:a:0",
            "-vn",
            "-sn",
            "-dn",
            "-c:a",
            "libopus",
            "-b:a",
            &bitrate_arg,
            "-vbr",
            "on",
            "-compression_level",
            "10",
            "-application",
            "audio",
            "-f",
            "ogg",
        ])
        .arg(&output_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Oxygen requiere FFmpeg con soporte de codificación Opus (libopus)")?;

    let write_error = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("No se pudo abrir la entrada de FFmpeg"))?
        .write_all(data)
        .err();
    let result = child.wait_with_output()?;
    if !result.status.success() {
        let detail = String::from_utf8_lossy(&result.stderr);
        bail!("FFmpeg no pudo recodificar el audio: {}", detail.trim());
    }
    if let Some(error) = write_error {
        return Err(error).context("No se pudieron enviar todos los datos de audio a FFmpeg");
    }
    let encoded = std::fs::read(&output_path)
        .with_context(|| format!("FFmpeg no creó la salida {}", output_path.display()))?;
    if !encoded.starts_with(b"OggS") {
        bail!("FFmpeg no produjo un flujo Opus/Ogg válido");
    }
    Ok(encoded)
}

struct TempOutput(std::path::PathBuf);

impl Drop for TempOutput {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_fixture() -> Vec<u8> {
        let samples: Vec<i16> = (0..4800)
            .map(|i| {
                ((i as f64 * 440.0 * std::f64::consts::TAU / 48_000.0).sin() * 16_000.0) as i16
            })
            .collect();
        let data_len = (samples.len() * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_len as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&96_000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        for sample in samples {
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        wav
    }

    #[test]
    fn recognizes_common_audio_signatures() {
        validate_audio(&wav_fixture()).unwrap();
        validate_audio(b"fLaC\x00\x00\x00\x22").unwrap();
        validate_audio(b"ID3\x04\x00\x00\x00\x00\x00\x00").unwrap();
        validate_audio(b"OggS\x00\x00\x00\x00OpusHead").unwrap();
        validate_audio(b"OggS\x00\x00\x00\x00\x01vorbis").unwrap();
        validate_audio(b"OggS\x00\x00\x00\x00\x7fFLAC").unwrap();
        assert!(validate_audio(b"not audio").is_err());
    }

    #[test]
    fn encodes_audio_as_lossy_opus_when_ffmpeg_supports_libopus() {
        let encoders = match Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()
        {
            Ok(output) if output.status.success() => {
                String::from_utf8_lossy(&output.stdout).into_owned()
            }
            _ => return,
        };
        if !encoders.contains("libopus") {
            return;
        }
        let original = wav_fixture();
        let opus = encode_lossy_opus(&original, 96).unwrap();
        assert!(opus.starts_with(b"OggS"));
        assert_ne!(opus, original);
        assert!(encode_lossy_opus(&original, 31).is_err());
        assert!(encode_lossy_opus(b"not audio", 96).is_err());
    }
}
