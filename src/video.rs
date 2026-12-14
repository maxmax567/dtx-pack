use anyhow::{anyhow, bail, Context, Result};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const ISO_VIDEO_BRANDS: [&[u8; 4]; 19] = [
    b"isom", b"iso2", b"iso6", b"iso8", b"mp41", b"mp42", b"avc1", b"M4V ", b"M4VH", b"M4VP",
    b"qt  ", b"3gp4", b"3gp5", b"3g2a", b"F4V ", b"MSNV", b"dash", b"hvc1", b"av01",
];

/// Comprueba firmas de contenedores de vídeo habituales; no decodifica ni recodifica.
pub fn validate_video(data: &[u8]) -> Result<()> {
    if is_iso_bmff_video(data)
        || is_matroska(data)
        || is_avi(data)
        || is_flv(data)
        || is_mpeg_program_stream(data)
        || is_mpeg_transport_stream(data)
        || is_ogg_theora(data)
    {
        return Ok(());
    }

    bail!("Berilium o Carbón requiere un vídeo reconocido: MP4/MOV/3GP, MKV/WebM, AVI, FLV, MPEG-TS/PS u Ogg Theora")
}

/// Recodifica el primer flujo de vídeo como H.264/Matroska con pérdida.
/// El CRF de x264 crece con el nivel: 8 conserva más calidad y 26 pierde más.
/// Las pistas de audio, si existen, se copian sin recodificarlas.
pub fn encode_lossy_h264_mkv(data: &[u8], crf: u8) -> Result<Vec<u8>> {
    if !(8..=26).contains(&crf) {
        bail!("El nivel Carbón debe estar entre 8 y 26");
    }
    validate_video(data)?;

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let output_path =
        std::env::temp_dir().join(format!("dtx-carbon-{}-{nonce}.mkv", std::process::id()));
    let _cleanup = TempOutput(output_path.clone());
    let crf_arg = crf.to_string();
    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-i",
            "pipe:0",
            "-map",
            "0:v:0",
            "-map",
            "0:a?",
            "-c:v",
            "libx264",
            "-preset",
            "medium",
            "-crf",
            &crf_arg,
            "-c:a",
            "copy",
            "-f",
            "matroska",
        ])
        .arg(&output_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Carbón requiere FFmpeg instalado y accesible como `ffmpeg`")?;

    let write_error = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("No se pudo abrir la entrada de FFmpeg"))?
        .write_all(data)
        .err();
    let result = child.wait_with_output()?;
    if !result.status.success() {
        let detail = String::from_utf8_lossy(&result.stderr);
        bail!("FFmpeg no pudo recodificar el vídeo: {}", detail.trim());
    }
    if let Some(error) = write_error {
        return Err(error).context("No se pudieron enviar todos los datos a FFmpeg");
    }
    let encoded = std::fs::read(&output_path)
        .with_context(|| format!("FFmpeg no creó la salida {}", output_path.display()))?;
    if encoded.is_empty() {
        bail!("FFmpeg produjo un vídeo vacío");
    }
    Ok(encoded)
}

struct TempOutput(std::path::PathBuf);

impl Drop for TempOutput {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn is_iso_bmff_video(data: &[u8]) -> bool {
    let search_end = data.len().min(65_536);
    let prefix = &data[..search_end];
    for (type_offset, marker) in prefix.windows(4).enumerate() {
        if marker != b"ftyp" || type_offset < 4 {
            continue;
        }
        let box_start = type_offset - 4;
        let size32 = u32::from_be_bytes(prefix[box_start..type_offset].try_into().unwrap()) as u64;
        let (brand_start, box_end) = if size32 == 1 {
            let Some(size_bytes) = prefix.get(type_offset + 4..type_offset + 12) else {
                continue;
            };
            let size64 = u64::from_be_bytes(size_bytes.try_into().unwrap());
            (
                type_offset + 12,
                if size64 == 0 {
                    prefix.len()
                } else {
                    (box_start as u64 + size64).min(prefix.len() as u64) as usize
                },
            )
        } else {
            let end = if size32 == 0 {
                prefix.len()
            } else {
                (box_start as u64 + size32).min(prefix.len() as u64) as usize
            };
            (type_offset + 4, end)
        };
        if box_end < brand_start + 8 {
            continue;
        }
        let major = &prefix[brand_start..brand_start + 4];
        let compatible = &prefix[brand_start + 8..box_end];
        if ISO_VIDEO_BRANDS.iter().any(|brand| {
            major == brand.as_slice()
                || compatible
                    .chunks_exact(4)
                    .any(|compatible_brand| compatible_brand == brand.as_slice())
        }) {
            return true;
        }
    }
    false
}

fn is_matroska(data: &[u8]) -> bool {
    if !data.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return false;
    }
    let header = &data[..data.len().min(4096)];
    header.windows(8).any(|window| window == b"matroska")
        || header.windows(4).any(|window| window == b"webm")
}

fn is_avi(data: &[u8]) -> bool {
    data.len() >= 12
        && &data[..4] == b"RIFF"
        && (&data[8..12] == b"AVI " || &data[8..12] == b"AVIX")
}

fn is_flv(data: &[u8]) -> bool {
    data.len() >= 9
        && &data[..3] == b"FLV"
        && data[3] == 1
        && u32::from_be_bytes(data[5..9].try_into().unwrap()) >= 9
}

fn is_mpeg_program_stream(data: &[u8]) -> bool {
    data.starts_with(&[0x00, 0x00, 0x01, 0xba])
}

fn is_mpeg_transport_stream(data: &[u8]) -> bool {
    [188usize, 192, 204].into_iter().any(|packet_size| {
        [0usize, 4].into_iter().any(|offset| {
            data.len() >= offset + packet_size * 2 + 1
                && data[offset] == 0x47
                && data[offset + packet_size] == 0x47
                && data[offset + packet_size * 2] == 0x47
        })
    })
}

fn is_ogg_theora(data: &[u8]) -> bool {
    data.windows(7)
        .any(|window| window == [0x80, b't', b'h', b'e', b'o', b'r', b'a'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_common_video_container_signatures() {
        let mp4 = b"\0\0\0\x18ftypisom\0\0\0\0isommp42";
        let mkv = b"\x1a\x45\xdf\xa3\0\0\0\0\x42\x82\x84webm";
        let avi = b"RIFF\x10\0\0\0AVI ";
        let flv = b"FLV\x01\x05\0\0\0\x09";
        let mut transport_stream = vec![0u8; 188 * 3];
        transport_stream[0] = 0x47;
        transport_stream[188] = 0x47;
        transport_stream[376] = 0x47;

        for sample in [
            mp4.as_slice(),
            mkv,
            avi,
            flv,
            &[0, 0, 1, 0xba],
            transport_stream.as_slice(),
        ] {
            validate_video(sample).unwrap();
        }
    }

    #[test]
    fn rejects_non_video_and_image_signatures() {
        assert!(validate_video(b"texto normal").is_err());
        assert!(validate_video(b"\x89PNG\r\n\x1a\n").is_err());
        assert!(validate_video(b"\0\0\0\x18ftypavif\0\0\0\0avif").is_err());
    }
}
