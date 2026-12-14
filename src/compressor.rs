use anyhow::{anyhow, bail, Result};
use std::io::{Cursor, Read, Write};
use std::time::Instant;
use tokenizers::Tokenizer;
use zstd::stream::{decode_all, encode_all};

use crate::aurora_ffi::{aurora_compress_bytes, aurora_decompress_bytes};
use crate::deuterium::{deuterium_compress, deuterium_decompress};
use crate::format::{
    compute_crc32, DtxHeader, FLAG_AURORA, FLAG_DEUTERIUM, FLAG_FAST, FLAG_FAST_SPEED,
    FLAG_HAS_TOKENIZER, FLAG_IDS_U16, FLAG_IDS_U8, FLAG_RAW, VERSION_AURORA, VERSION_BERILIUM,
    VERSION_BORON, VERSION_CARBON, VERSION_DEUTERIUM, VERSION_FAST, VERSION_FAST_SPEED,
    VERSION_LITHIUM, VERSION_NITROGEN, VERSION_OXYGEN, VERSION_PROTIUM, VERSION_TRITIUM,
};

#[derive(Debug, Clone)]
pub struct CompressConfig {
    pub level: i32,
    pub tokenizer_level: i32,
    pub embed_tokenizer: bool,
}
impl Default for CompressConfig {
    fn default() -> Self {
        Self {
            level: 19,
            tokenizer_level: 9,
            embed_tokenizer: true,
        }
    }
}
#[derive(Debug, Clone)]
pub struct CompressOutcome {
    pub orig_size: usize,
    pub comp_size: usize,
    pub num_tokens: usize,
    pub was_raw: bool,
    pub embedded: bool,
}
fn zstd_encode(data: &[u8], level: i32) -> Result<Vec<u8>> {
    encode_all(data, level).map_err(|e| anyhow!("Error zstd: {}", e))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdWidth {
    U8,
    U16,
    U32,
}
impl IdWidth {
    pub fn for_vocab(vocab: usize) -> Self {
        if vocab <= 256 {
            Self::U8
        } else if vocab <= 65536 {
            Self::U16
        } else {
            Self::U32
        }
    }
    pub fn flag(self) -> u8 {
        match self {
            Self::U8 => FLAG_IDS_U8,
            Self::U16 => FLAG_IDS_U16,
            Self::U32 => 0,
        }
    }
    pub fn from_flags(flags: u8) -> Self {
        if flags & FLAG_IDS_U8 != 0 {
            Self::U8
        } else if flags & FLAG_IDS_U16 != 0 {
            Self::U16
        } else {
            Self::U32
        }
    }
}
pub fn pack_ids(ids: &[u32], width: IdWidth) -> Vec<u8> {
    match width {
        IdWidth::U8 => ids.iter().map(|&id| id as u8).collect(),
        IdWidth::U16 => {
            let mut out = Vec::with_capacity(ids.len() * 2);
            for &id in ids {
                out.extend_from_slice(&(id as u16).to_le_bytes());
            }
            out
        }
        IdWidth::U32 => {
            let mut out = Vec::with_capacity(ids.len() * 4);
            for &id in ids {
                out.extend_from_slice(&id.to_le_bytes());
            }
            out
        }
    }
}
pub fn unpack_ids(bytes: &[u8], width: IdWidth) -> Result<Vec<u32>> {
    match width {
        IdWidth::U8 => Ok(bytes.iter().map(|&b| b as u32).collect()),
        IdWidth::U16 => {
            if !bytes.len().is_multiple_of(2) {
                bail!("Payload FAST corrupto: tamano de ids no multiplo de 2");
            }
            Ok(bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]) as u32)
                .collect())
        }
        IdWidth::U32 => {
            if !bytes.len().is_multiple_of(4) {
                bail!("Payload corrupto: tamano de ids no multiplo de 4");
            }
            Ok(bytes
                .chunks_exact(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect())
        }
    }
}

pub fn compress<W: Write>(
    writer: &mut W,
    data: &[u8],
    tokenizer: &Tokenizer,
    config: &CompressConfig,
) -> Result<CompressOutcome> {
    let Ok(text) = std::str::from_utf8(data) else {
        return compress_raw(writer, data, config);
    };
    let encoding = tokenizer
        .encode(text, false)
        .map_err(|e| anyhow!("Error tokenizando: {}", e))?;
    let ids = encoding.get_ids();
    let num_tokens = ids.len();
    let mut ids_bytes = Vec::with_capacity(ids.len() * 4);
    for &id in ids {
        ids_bytes.extend_from_slice(&id.to_le_bytes());
    }
    let payload = zstd_encode(&ids_bytes, config.level)?;
    let (tok_bytes, flags) = if config.embed_tokenizer {
        let tok_json = tokenizer
            .to_string(false)
            .map_err(|e| anyhow!("Error serializando tokenizador: {}", e))?;
        let bytes = zstd_encode(tok_json.as_bytes(), config.tokenizer_level)?;
        (bytes, FLAG_HAS_TOKENIZER)
    } else {
        (Vec::new(), 0)
    };
    let header = DtxHeader {
        version: crate::format::VERSION,
        orig_size: data.len() as u64,
        tokenizer_size: tok_bytes.len() as u32,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(data),
        flags,
    };
    header.write(writer)?;
    writer.write_all(&tok_bytes)?;
    writer.write_all(&payload)?;
    let total_size = DtxHeader::SIZE + tok_bytes.len() + payload.len();
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: total_size,
        num_tokens,
        was_raw: false,
        embedded: config.embed_tokenizer,
    })
}

pub fn compress_fast<W: Write>(
    writer: &mut W,
    data: &[u8],
    tokenizer: &Tokenizer,
    config: &CompressConfig,
) -> Result<CompressOutcome> {
    let Ok(text) = std::str::from_utf8(data) else {
        return compress_raw(writer, data, config);
    };
    let encoding = tokenizer
        .encode(text, false)
        .map_err(|e| anyhow!("Error tokenizando: {}", e))?;
    let ids = encoding.get_ids();
    let num_tokens = ids.len();
    let width = IdWidth::for_vocab(tokenizer.get_vocab_size(true));
    let ids_bytes = pack_ids(ids, width);
    let payload = zstd_encode(&ids_bytes, config.level)?;
    let (tok_bytes, mut flags) = if config.embed_tokenizer {
        let tok_json = tokenizer
            .to_string(false)
            .map_err(|e| anyhow!("Error serializando tokenizador: {}", e))?;
        let bytes = zstd_encode(tok_json.as_bytes(), config.tokenizer_level)?;
        (bytes, FLAG_HAS_TOKENIZER)
    } else {
        (Vec::new(), 0)
    };
    flags |= FLAG_FAST | width.flag();
    let header = DtxHeader {
        version: VERSION_FAST,
        orig_size: data.len() as u64,
        tokenizer_size: tok_bytes.len() as u32,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(data),
        flags,
    };
    header.write(writer)?;
    writer.write_all(&tok_bytes)?;
    writer.write_all(&payload)?;
    let total_size = DtxHeader::SIZE + tok_bytes.len() + payload.len();
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: total_size,
        num_tokens,
        was_raw: false,
        embedded: config.embed_tokenizer,
    })
}

// ---------- FAST-S: FAST con nivel de velocidad 1..=9 ----------
// 1 = lo mas rapido, 9 = lo que mas comprime. El 3 es el FAST que ya tenias.
// El nivel solo elige zstd + si se embebe el tokenizador, no cambia el formato
// de ids: sigue siendo FAST (u8/u16/u32). Por eso descomprimir no necesita
// saber el nivel, solo que es FAST-S.
pub fn fast_speed_to_zstd(speed: u8) -> i32 {
    match speed {
        0 | 1 => 1,
        2 => 2,
        3 => 3,
        4 => 5,
        5 => 9,
        6 => 12,
        7 => 15,
        8 => 19,
        _ => 22,
    }
}
pub fn fast_speed_to_tokenizer_level(speed: u8) -> i32 {
    match speed {
        0 | 1 => 1,
        2 => 3,
        3 => 3,
        4 => 6,
        _ => 9,
    }
}
pub fn fast_speed_to_embed(speed: u8) -> bool {
    // 1-2 no embeben: mas rapido y .dtx mas pequeno, pero para descomprimir
    // hay que pasar --tokenizer. 3+ embeben, como FAST normal.
    speed >= 3
}
pub fn fast_speed_name(speed: u8) -> &'static str {
    match speed {
        0 | 1 => "FAST-S1 ultra-rapido",
        2 => "FAST-S2",
        3 => "FAST-S3 (FAST normal)",
        4 => "FAST-S4",
        5 => "FAST-S5",
        6 => "FAST-S6",
        7 => "FAST-S7",
        8 => "FAST-S8",
        _ => "FAST-S9 maximo",
    }
}

pub fn compress_fast_speed<W: Write>(
    writer: &mut W,
    data: &[u8],
    tokenizer: &Tokenizer,
    speed: u8,
    config: &CompressConfig,
) -> Result<CompressOutcome> {
    let speed = speed.clamp(1, 9);
    let Ok(text) = std::str::from_utf8(data) else {
        // Sin UTF-8, RAW con el zstd del nivel, para que S1 siga siendo rapido
        // incluso en binario.
        let raw_cfg = CompressConfig {
            level: fast_speed_to_zstd(speed),
            embed_tokenizer: false,
            ..config.clone()
        };
        return compress_raw(writer, data, &raw_cfg);
    };
    let encoding = tokenizer
        .encode(text, false)
        .map_err(|e| anyhow!("Error tokenizando: {}", e))?;
    let ids = encoding.get_ids();
    let num_tokens = ids.len();
    let width = IdWidth::for_vocab(tokenizer.get_vocab_size(true));
    let ids_bytes = pack_ids(ids, width);
    let zstd_level = fast_speed_to_zstd(speed);
    let payload = zstd_encode(&ids_bytes, zstd_level)?;
    // Embeber solo si el nivel lo quiere Y el usuario no lo ha desmarcado.
    // Asi --no-embed / desmarcar Embeber sigue funcionando en FAST-S.
    let embed = fast_speed_to_embed(speed) && config.embed_tokenizer;
    let (tok_bytes, mut flags) = if embed {
        let tok_json = tokenizer
            .to_string(false)
            .map_err(|e| anyhow!("Error serializando tokenizador: {}", e))?;
        let bytes = zstd_encode(tok_json.as_bytes(), fast_speed_to_tokenizer_level(speed))?;
        (bytes, FLAG_HAS_TOKENIZER)
    } else {
        (Vec::new(), 0)
    };
    flags |= FLAG_FAST_SPEED | width.flag();
    let header = DtxHeader {
        version: VERSION_FAST_SPEED,
        orig_size: data.len() as u64,
        tokenizer_size: tok_bytes.len() as u32,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(data),
        flags,
    };
    header.write(writer)?;
    writer.write_all(&tok_bytes)?;
    writer.write_all(&payload)?;
    let total_size = DtxHeader::SIZE + tok_bytes.len() + payload.len();
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: total_size,
        num_tokens,
        was_raw: false,
        embedded: embed,
    })
}

pub fn compress_raw<W: Write>(
    writer: &mut W,
    data: &[u8],
    config: &CompressConfig,
) -> Result<CompressOutcome> {
    let payload = zstd_encode(data, config.level)?;
    let header = DtxHeader {
        version: crate::format::VERSION,
        orig_size: data.len() as u64,
        tokenizer_size: 0,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(data),
        flags: FLAG_RAW,
    };
    header.write(writer)?;
    writer.write_all(&payload)?;
    let total_size = DtxHeader::SIZE + payload.len();
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: total_size,
        num_tokens: 0,
        was_raw: true,
        embedded: false,
    })
}

// [STRIPPED 76 bytes] AURORA (C, sin reescribir)
// [STRIPPED 77 bytes] El payload es el formato propio de Aurora (6 bytes de cabecera + datos).
// El .dtx lo envuelve para anadir CRC32 y tamano original, que Aurora no tiene.
// No necesita tokenizador, trabaja a nivel de bytes.
pub fn compress_aurora<W: Write>(writer: &mut W, data: &[u8]) -> Result<CompressOutcome> {
    let payload = aurora_compress_bytes(data)?;
    let header = DtxHeader {
        version: VERSION_AURORA,
        orig_size: data.len() as u64,
        tokenizer_size: 0,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(data),
        flags: FLAG_AURORA,
    };
    header.write(writer)?;
    writer.write_all(&payload)?;
    let total_size = DtxHeader::SIZE + payload.len();
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: total_size,
        num_tokens: 0,
        was_raw: false,
        embedded: false,
    })
}

// DEUTERIUM (Rust, opcion A): BWT + MTF + RLE + Range Coder orden 1.
// No necesita tokenizador, trabaja a nivel de bytes como Aurora.
pub fn compress_deuterium<W: Write>(writer: &mut W, data: &[u8]) -> Result<CompressOutcome> {
    let payload = deuterium_compress(data);
    let header = DtxHeader {
        version: VERSION_DEUTERIUM,
        orig_size: data.len() as u64,
        tokenizer_size: 0,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(data),
        flags: FLAG_DEUTERIUM,
    };
    header.write(writer)?;
    writer.write_all(&payload)?;
    let total_size = DtxHeader::SIZE + payload.len();
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: total_size,
        num_tokens: 0,
        was_raw: false,
        embedded: false,
    })
}

// Protium prioriza el tamaño (zstd 22); Tritium prioriza la velocidad (zstd 1).
pub fn compress_protium<W: Write>(writer: &mut W, data: &[u8]) -> Result<CompressOutcome> {
    compress_zstd_profile(writer, data, 22, VERSION_PROTIUM)
}

pub fn compress_tritium<W: Write>(writer: &mut W, data: &[u8]) -> Result<CompressOutcome> {
    compress_zstd_profile(writer, data, 1, VERSION_TRITIUM)
}

/// Comprime una imagen como bytes originales: el formato de origen se conserva
/// exactamente al descomprimir. El nivel es esfuerzo de búsqueda: se prueban
/// todos los niveles zstd de 3 al elegido y se conserva el payload más pequeño.
pub fn compress_lithium<W: Write>(
    writer: &mut W,
    data: &[u8],
    level: u8,
) -> Result<CompressOutcome> {
    if !(3..=13).contains(&level) {
        bail!("El nivel Lithium debe estar entre 3 y 13");
    }
    crate::images::validate_image(data)?;
    let mut payload = zstd_encode(data, 3)?;
    for candidate_level in 4..=level {
        let candidate = zstd_encode(data, candidate_level as i32)?;
        if candidate.len() < payload.len() {
            payload = candidate;
        }
    }
    let header = DtxHeader {
        version: VERSION_LITHIUM,
        orig_size: data.len() as u64,
        tokenizer_size: 0,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(data),
        flags: 0,
    };
    header.write(writer)?;
    writer.write_all(&payload)?;
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: DtxHeader::SIZE + payload.len(),
        num_tokens: 0,
        was_raw: false,
        embedded: false,
    })
}

/// Comprime un contenedor de vídeo sin recodificarlo. Prueba zstd del nivel 5
/// al nivel indicado y conserva el payload más pequeño para mantener el
/// esfuerzo monotónico y la restauración exacta de los bytes originales.
pub fn compress_berilium<W: Write>(
    writer: &mut W,
    data: &[u8],
    level: u8,
) -> Result<CompressOutcome> {
    if !(5..=16).contains(&level) {
        bail!("El nivel Berilium debe estar entre 5 y 16");
    }
    crate::video::validate_video(data)?;
    let mut payload = zstd_encode(data, 5)?;
    for candidate_level in 6..=level {
        let candidate = zstd_encode(data, candidate_level as i32)?;
        if candidate.len() < payload.len() {
            payload = candidate;
        }
    }
    let header = DtxHeader {
        version: VERSION_BERILIUM,
        orig_size: data.len() as u64,
        tokenizer_size: 0,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(data),
        flags: 0,
    };
    header.write(writer)?;
    writer.write_all(&payload)?;
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: DtxHeader::SIZE + payload.len(),
        num_tokens: 0,
        was_raw: false,
        embedded: false,
    })
}

/// JPEG quality used by Boron: level 6 maps to quality 95 and level 21 to 20.
fn boron_jpeg_quality(level: u8) -> u8 {
    95 - (level.clamp(6, 21) - 6) * 5
}

/// Re-encodes a raster image as lossy JPEG. Higher Boron levels mean more loss.
pub fn compress_boron<W: Write>(writer: &mut W, data: &[u8], level: u8) -> Result<CompressOutcome> {
    if !(6..=21).contains(&level) {
        bail!("El nivel Boron debe estar entre 6 y 21");
    }
    let payload = crate::images::encode_lossy_jpeg(data, boron_jpeg_quality(level))?;
    let header = DtxHeader {
        version: VERSION_BORON,
        orig_size: payload.len() as u64,
        tokenizer_size: 0,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(&payload),
        flags: 0,
    };
    header.write(writer)?;
    writer.write_all(&payload)?;
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: DtxHeader::SIZE + payload.len(),
        num_tokens: 0,
        was_raw: false,
        embedded: false,
    })
}

/// Re-encodes video as lossy H.264 in Matroska. Higher CRF means more loss.
pub fn compress_carbon<W: Write>(
    writer: &mut W,
    data: &[u8],
    level: u8,
) -> Result<CompressOutcome> {
    if !(8..=26).contains(&level) {
        bail!("El nivel Carbón debe estar entre 8 y 26");
    }
    let payload = crate::video::encode_lossy_h264_mkv(data, level)?;
    let header = DtxHeader {
        version: VERSION_CARBON,
        orig_size: payload.len() as u64,
        tokenizer_size: 0,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(&payload),
        flags: 0,
    };
    header.write(writer)?;
    writer.write_all(&payload)?;
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: DtxHeader::SIZE + payload.len(),
        num_tokens: 0,
        was_raw: false,
        embedded: false,
    })
}

/// Comprime un archivo de audio como bytes originales; la restauración es exacta.
pub fn compress_nitrogen<W: Write>(
    writer: &mut W,
    data: &[u8],
    level: u8,
) -> Result<CompressOutcome> {
    if !(3..=13).contains(&level) {
        bail!("El esfuerzo Nitrogen debe estar entre 3 y 13");
    }
    crate::audio::validate_audio(data)?;
    let mut payload = zstd_encode(data, 3)?;
    for candidate_level in 4..=level {
        let candidate = zstd_encode(data, candidate_level as i32)?;
        if candidate.len() < payload.len() {
            payload = candidate;
        }
    }
    let header = DtxHeader {
        version: VERSION_NITROGEN,
        orig_size: data.len() as u64,
        tokenizer_size: 0,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(data),
        flags: 0,
    };
    header.write(writer)?;
    writer.write_all(&payload)?;
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: DtxHeader::SIZE + payload.len(),
        num_tokens: 0,
        was_raw: false,
        embedded: false,
    })
}

/// Recodifica audio a Opus con pérdida; el bitrate objetivo va de 32 a 256 kbit/s.
pub fn compress_oxygen<W: Write>(
    writer: &mut W,
    data: &[u8],
    bitrate_kbps: u16,
) -> Result<CompressOutcome> {
    let payload = crate::audio::encode_lossy_opus(data, bitrate_kbps)?;
    let header = DtxHeader {
        version: VERSION_OXYGEN,
        orig_size: payload.len() as u64,
        tokenizer_size: 0,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(&payload),
        flags: 0,
    };
    header.write(writer)?;
    writer.write_all(&payload)?;
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: DtxHeader::SIZE + payload.len(),
        num_tokens: 0,
        was_raw: false,
        embedded: false,
    })
}

fn compress_zstd_profile<W: Write>(
    writer: &mut W,
    data: &[u8],
    level: i32,
    version: u8,
) -> Result<CompressOutcome> {
    let payload = zstd_encode(data, level)?;
    let header = DtxHeader {
        version,
        orig_size: data.len() as u64,
        tokenizer_size: 0,
        payload_size: payload.len() as u32,
        crc32: compute_crc32(data),
        flags: 0,
    };
    header.write(writer)?;
    writer.write_all(&payload)?;
    Ok(CompressOutcome {
        orig_size: data.len(),
        comp_size: DtxHeader::SIZE + payload.len(),
        num_tokens: 0,
        was_raw: false,
        embedded: false,
    })
}

pub fn decompress<R: Read>(
    reader: &mut R,
    external_tokenizer: Option<&Tokenizer>,
) -> Result<Vec<u8>> {
    let header = DtxHeader::read(reader)?;
    if header.is_raw() {
        let mut payload = vec![0u8; header.payload_size as usize];
        reader.read_exact(&mut payload)?;
        let result = decode_all(payload.as_slice())
            .map_err(|e| anyhow!("Error descomprimiendo payload RAW: {}", e))?;
        check_integrity(&result, &header)?;
        return Ok(result);
    }
    if header.is_aurora() {
        let mut payload = vec![0u8; header.payload_size as usize];
        reader.read_exact(&mut payload)?;
        let result = aurora_decompress_bytes(&payload)?;
        check_integrity(&result, &header)?;
        return Ok(result);
    }
    if header.is_deuterium() {
        let mut payload = vec![0u8; header.payload_size as usize];
        reader.read_exact(&mut payload)?;
        let result = deuterium_decompress(&payload)?;
        check_integrity(&result, &header)?;
        return Ok(result);
    }
    if header.is_nitrogen() {
        let mut payload = vec![0u8; header.payload_size as usize];
        reader.read_exact(&mut payload)?;
        let result = decode_all(payload.as_slice())
            .map_err(|e| anyhow!("Error descomprimiendo audio Nitrogen: {}", e))?;
        check_integrity(&result, &header)?;
        return Ok(result);
    }
    if header.is_lithium() {
        let mut payload = vec![0u8; header.payload_size as usize];
        reader.read_exact(&mut payload)?;
        let result = decode_all(payload.as_slice())
            .map_err(|e| anyhow!("Error descomprimiendo imagen Lithium: {}", e))?;
        check_integrity(&result, &header)?;
        return Ok(result);
    }
    if header.is_berilium() {
        let mut payload = vec![0u8; header.payload_size as usize];
        reader.read_exact(&mut payload)?;
        let result = decode_all(payload.as_slice())
            .map_err(|e| anyhow!("Error descomprimiendo vídeo Berilium: {}", e))?;
        check_integrity(&result, &header)?;
        return Ok(result);
    }
    if header.is_boron() || header.is_carbon() || header.is_oxygen() {
        let mut payload = vec![0u8; header.payload_size as usize];
        reader.read_exact(&mut payload)?;
        check_integrity(&payload, &header)?;
        return Ok(payload);
    }
    if header.is_protium() || header.is_tritium() {
        let mut payload = vec![0u8; header.payload_size as usize];
        reader.read_exact(&mut payload)?;
        let result = decode_all(payload.as_slice())
            .map_err(|e| anyhow!("Error descomprimiendo payload zstd Protium/Tritium: {}", e))?;
        check_integrity(&result, &header)?;
        return Ok(result);
    }
    let owned_tokenizer: Tokenizer;
    let tokenizer: &Tokenizer = if header.has_tokenizer() {
        let mut tok_bytes = vec![0u8; header.tokenizer_size as usize];
        reader.read_exact(&mut tok_bytes)?;
        let tok_json = decode_all(tok_bytes.as_slice())
            .map_err(|e| anyhow!("Error descomprimiendo tokenizador: {}", e))?;
        owned_tokenizer = Tokenizer::from_bytes(&tok_json)
            .map_err(|e| anyhow!("Error cargando tokenizador desde .dtx: {}", e))?;
        &owned_tokenizer
    } else {
        match external_tokenizer {
            Some(t) => t,
            None => bail!("Este .dtx no lleva el tokenizador embebido. Descomprime con --tokenizer <tokenizer.json>"),
        }
    };
    let mut payload = vec![0u8; header.payload_size as usize];
    reader.read_exact(&mut payload)?;
    let ids_bytes = decode_all(payload.as_slice())
        .map_err(|e| anyhow!("Error descomprimiendo payload: {}", e))?;
    let width = if header.is_fast() || header.is_fast_speed() {
        IdWidth::from_flags(header.flags)
    } else {
        IdWidth::U32
    };
    let ids = unpack_ids(&ids_bytes, width)?;
    let text = tokenizer
        .decode(&ids, true)
        .map_err(|e| anyhow!("Error decodificando tokens: {}", e))?;
    let result = text.into_bytes();
    check_integrity(&result, &header)?;
    Ok(result)
}

fn check_integrity(result: &[u8], header: &DtxHeader) -> Result<()> {
    if result.len() as u64 != header.orig_size {
        bail!(
            "Tamano no coincide: esperado {}, obtenido {}",
            header.orig_size,
            result.len()
        );
    }
    if compute_crc32(result) != header.crc32 {
        bail!("CRC32 no coincide: archivo corrupto");
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct BenchRow {
    pub name: String,
    pub comp_size: usize,
    pub comp_ms: f64,
    pub decomp_ms: f64,
    pub total_mb_s: f64,
    pub ratio_pct: f64,
    pub tokens: usize,
    pub ok: bool,
}
fn bench_one<F>(name: &str, data: &[u8], tok: Option<&Tokenizer>, f: F) -> BenchRow
where
    F: FnOnce(&mut Vec<u8>) -> Result<CompressOutcome>,
{
    let t0 = Instant::now();
    let mut buf: Vec<u8> = Vec::new();
    let outcome = match f(&mut buf) {
        Ok(o) => o,
        Err(e) => {
            return BenchRow {
                name: format!("{} (ERROR: {})", name, e),
                comp_size: 0,
                comp_ms: 0.0,
                decomp_ms: 0.0,
                total_mb_s: 0.0,
                ratio_pct: 0.0,
                tokens: 0,
                ok: false,
            }
        }
    };
    let comp_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t1 = Instant::now();
    let mut cursor = Cursor::new(buf);
    let back = decompress(&mut cursor, tok);
    let decomp_ms = t1.elapsed().as_secs_f64() * 1000.0;
    let ok = matches!(&back, Ok(b) if b.as_slice() == data);
    let total_ms = comp_ms + decomp_ms;
    let total_mb_s = if total_ms > 0.0 {
        (data.len() as f64 / 1_000_000.0) / (total_ms / 1000.0)
    } else {
        0.0
    };
    BenchRow {
        name: name.to_string(),
        comp_size: outcome.comp_size,
        comp_ms,
        decomp_ms,
        total_mb_s,
        ratio_pct: outcome.comp_size as f64 / data.len().max(1) as f64 * 100.0,
        tokens: outcome.num_tokens,
        ok,
    }
}
pub fn run_benchmark(data: &[u8], tokenizer: Option<&Tokenizer>) -> Vec<BenchRow> {
    let mut rows = Vec::new();
    rows.push(bench_one("RAW zstd lvl 3", data, None, |w| {
        compress_raw(
            w,
            data,
            &CompressConfig {
                level: 3,
                ..Default::default()
            },
        )
    }));
    rows.push(bench_one("RAW zstd lvl 19", data, None, |w| {
        compress_raw(
            w,
            data,
            &CompressConfig {
                level: 19,
                ..Default::default()
            },
        )
    }));
    rows.push(bench_one("Tritium zstd lvl 1 (rápido)", data, None, |w| {
        compress_tritium(w, data)
    }));
    rows.push(bench_one(
        "Protium zstd lvl 22 (compacto)",
        data,
        None,
        |w| compress_protium(w, data),
    ));
    if crate::images::validate_image(data).is_ok() {
        for level in [3u8, 9, 13] {
            let name = format!("Lithium esfuerzo {level} (lossless)");
            rows.push(bench_one(&name, data, None, |w| {
                compress_lithium(w, data, level)
            }));
        }
    }
    if crate::video::validate_video(data).is_ok() {
        for level in [5u8, 10, 16] {
            let name = format!("Berilium nivel {level} (vídeo lossless)");
            rows.push(bench_one(&name, data, None, |w| {
                compress_berilium(w, data, level)
            }));
        }
    }
    if crate::audio::validate_audio(data).is_ok() {
        for level in [3u8, 9, 13] {
            let name = format!("Nitrogen esfuerzo {level} (audio lossless)");
            rows.push(bench_one(&name, data, None, |w| {
                compress_nitrogen(w, data, level)
            }));
        }
    }
    if let Some(tok) = tokenizer {
        rows.push(bench_one("BPE viejo u32 + zstd 19", data, Some(tok), |w| {
            compress(
                w,
                data,
                tok,
                &CompressConfig {
                    level: 19,
                    embed_tokenizer: true,
                    ..Default::default()
                },
            )
        }));
        rows.push(bench_one(
            "BPE FAST u8/u16 + zstd 3",
            data,
            Some(tok),
            |w| {
                compress_fast(
                    w,
                    data,
                    tok,
                    &CompressConfig {
                        level: 3,
                        embed_tokenizer: true,
                        ..Default::default()
                    },
                )
            },
        ));
        rows.push(bench_one(
            "BPE FAST u8/u16 + zstd 19",
            data,
            Some(tok),
            |w| {
                compress_fast(
                    w,
                    data,
                    tok,
                    &CompressConfig {
                        level: 19,
                        embed_tokenizer: true,
                        ..Default::default()
                    },
                )
            },
        ));
        rows.push(bench_one(
            "BPE FAST u8/u16 + zstd 3 sin embeber",
            data,
            Some(tok),
            |w| {
                compress_fast(
                    w,
                    data,
                    tok,
                    &CompressConfig {
                        level: 3,
                        embed_tokenizer: false,
                        ..Default::default()
                    },
                )
            },
        ));
    }
    // Aurora es muy lento y con mucha memoria: en benchmark solo si el archivo es pequeno.
    // Si no, no lo intentamos para no congelar la GUI.
    if data.len() <= 200_000 {
        rows.push(bench_one("Aurora (C) context-mixing", data, None, |w| {
            compress_aurora(w, data)
        }));
    } else {
        rows.push(BenchRow {
            name: "Aurora (C) - saltado: >200KB, usa un archivo pequeno para medirlo".to_string(),
            comp_size: 0,
            comp_ms: 0.0,
            decomp_ms: 0.0,
            total_mb_s: 0.0,
            ratio_pct: 0.0,
            tokens: 0,
            ok: false,
        });
    }
    // FAST-S: el mismo FAST, con 3 niveles para ver el tradeoff velocidad / ratio.
    if let Some(tok) = tokenizer {
        rows.push(bench_one(
            "FAST-S1 (zstd 1, sin embeber)",
            data,
            Some(tok),
            |w| {
                compress_fast_speed(
                    w,
                    data,
                    tok,
                    1,
                    &CompressConfig {
                        level: 1,
                        embed_tokenizer: false,
                        ..Default::default()
                    },
                )
            },
        ));
        rows.push(bench_one(
            "FAST-S5 (zstd 9, embebido)",
            data,
            Some(tok),
            |w| {
                compress_fast_speed(
                    w,
                    data,
                    tok,
                    5,
                    &CompressConfig {
                        level: 9,
                        embed_tokenizer: true,
                        ..Default::default()
                    },
                )
            },
        ));
        rows.push(bench_one(
            "FAST-S9 (zstd 22, embebido)",
            data,
            Some(tok),
            |w| {
                compress_fast_speed(
                    w,
                    data,
                    tok,
                    9,
                    &CompressConfig {
                        level: 22,
                        embed_tokenizer: true,
                        ..Default::default()
                    },
                )
            },
        ));
    }
    rows.push(bench_one(
        "Deuterium (Rust) BWT+MTF+RLE+Range1",
        data,
        None,
        |w| compress_deuterium(w, data),
    ));
    // Auto: selector con muestra, mide seleccion + compresion completa.
    rows.push(bench_one("Auto (selector)", data, tokenizer, |w| {
        let out = crate::auto::auto_compress(w, data, tokenizer, &CompressConfig::default())?;
        Ok(out.outcome)
    }));
    rows
}

#[cfg(test)]
mod profile_tests {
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
    fn protium_and_tritium_roundtrip() {
        let data = b"prueba de compresion multibyte: acentos, bytes y repeticiones\n".repeat(200);
        for compress_fn in [
            compress_protium as fn(&mut Vec<u8>, &[u8]) -> Result<CompressOutcome>,
            compress_tritium as fn(&mut Vec<u8>, &[u8]) -> Result<CompressOutcome>,
        ] {
            let mut encoded = Vec::new();
            compress_fn(&mut encoded, &data).unwrap();
            let decoded = decompress(&mut Cursor::new(encoded), None).unwrap();
            assert_eq!(decoded, data);
        }
    }

    #[test]
    fn lithium_roundtrips_image_bytes_at_levels_3_to_13() {
        let image = image::DynamicImage::new_rgba8(8, 8);
        let mut source = Cursor::new(Vec::new());
        image
            .write_to(&mut source, image::ImageFormat::Png)
            .unwrap();
        let original = source.into_inner();

        let mut previous_size: Option<usize> = None;
        for level in 3..=13 {
            let mut encoded = Vec::new();
            compress_lithium(&mut encoded, &original, level).unwrap();
            let size = encoded.len();
            if let Some(previous_size) = previous_size {
                assert!(
                    size <= previous_size,
                    "Lithium nivel {level} no debe empeorar el ratio"
                );
            }
            let decoded = decompress(&mut Cursor::new(encoded), None).unwrap();
            assert_eq!(decoded, original, "nivel Lithium {level}");
            previous_size = Some(size);
        }
        assert!(compress_lithium(&mut Vec::new(), &original, 2).is_err());
        assert!(compress_lithium(&mut Vec::new(), b"no es una imagen", 9).is_err());
    }

    #[test]
    fn nitrogen_roundtrips_audio_bytes_at_effort_levels() {
        let audio = wav_fixture();
        let mut previous_size = None;
        for level in [3u8, 9, 13] {
            let mut encoded = Vec::new();
            compress_nitrogen(&mut encoded, &audio, level).unwrap();
            if let Some(previous_size) = previous_size {
                assert!(encoded.len() <= previous_size, "Nitrogen nivel {level}");
            }
            let header = DtxHeader::read(&mut Cursor::new(encoded.as_slice())).unwrap();
            assert!(header.is_nitrogen());
            assert_eq!(decompress(&mut Cursor::new(encoded), None).unwrap(), audio);
            previous_size = Some(header.payload_size as usize + DtxHeader::SIZE);
        }
        assert!(compress_nitrogen(&mut Vec::new(), &audio, 2).is_err());
        assert!(compress_nitrogen(&mut Vec::new(), b"not audio", 9).is_err());
    }

    #[test]
    fn oxygen_roundtrips_dtx_envelope_with_lossy_opus_payload() {
        let encoders = match std::process::Command::new("ffmpeg")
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

        let audio = wav_fixture();
        let mut encoded = Vec::new();
        compress_oxygen(&mut encoded, &audio, 96).unwrap();
        let header = DtxHeader::read(&mut Cursor::new(encoded.as_slice())).unwrap();
        assert!(header.is_oxygen());
        let restored = decompress(&mut Cursor::new(encoded), None).unwrap();
        assert!(restored.starts_with(b"OggS"));
        assert_ne!(restored, audio);
        crate::audio::validate_audio(&restored).unwrap();
        assert!(compress_oxygen(&mut Vec::new(), &audio, 31).is_err());
    }

    #[test]
    fn boron_recodes_images_lossily_and_checks_level_range() {
        let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(64, 48, |x, y| {
            image::Rgb([x as u8 * 3, y as u8 * 5, (x + y) as u8 * 2])
        }));
        let mut source = Cursor::new(Vec::new());
        image
            .write_to(&mut source, image::ImageFormat::Png)
            .unwrap();
        let original = source.into_inner();

        assert_eq!(boron_jpeg_quality(6), 95);
        assert_eq!(boron_jpeg_quality(21), 20);
        for level in [6u8, 13, 21] {
            let mut encoded = Vec::new();
            compress_boron(&mut encoded, &original, level).unwrap();
            let header = DtxHeader::read(&mut Cursor::new(encoded.as_slice())).unwrap();
            assert!(header.is_boron());
            let restored = decompress(&mut Cursor::new(encoded), None).unwrap();
            assert!(restored.starts_with(&[0xff, 0xd8, 0xff]));
            assert_ne!(
                restored, original,
                "Boron nivel {level} debe ser con pérdida"
            );
            let decoded = image::load_from_memory(&restored).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (64, 48));
        }
        assert!(compress_boron(&mut Vec::new(), &original, 5).is_err());
        assert!(compress_boron(&mut Vec::new(), &original, 22).is_err());
        assert!(compress_boron(&mut Vec::new(), b"no es una imagen", 13).is_err());
    }

    #[test]
    fn berilium_roundtrips_video_bytes_and_keeps_best_candidate() {
        let mut video = b"\0\0\0\x18ftypisom\0\0\0\0isommp42".to_vec();
        video.extend_from_slice(&b"synthetic video frame payload\n".repeat(2_000));

        let mut previous_size = None;
        for level in [5u8, 10, 16] {
            let mut encoded = Vec::new();
            compress_berilium(&mut encoded, &video, level).unwrap();
            if let Some(previous_size) = previous_size {
                assert!(encoded.len() <= previous_size, "Berilium nivel {level}");
            }
            let encoded_size = encoded.len();
            let header = DtxHeader::read(&mut Cursor::new(encoded.as_slice())).unwrap();
            assert!(header.is_berilium());
            let decoded = decompress(&mut Cursor::new(encoded), None).unwrap();
            assert_eq!(decoded, video, "Berilium nivel {level}");
            previous_size = Some(encoded_size);
        }
        assert!(compress_berilium(&mut Vec::new(), &video, 4).is_err());
        assert!(compress_berilium(&mut Vec::new(), &video, 17).is_err());
        assert!(compress_berilium(&mut Vec::new(), b"not a video", 10).is_err());
    }

    #[test]
    fn carbon_recodes_video_lossily_and_checks_level_range() {
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_err()
        {
            return;
        }
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("dtx-carbon-test-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let input_path = root.join("input.mp4");
        let generated = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=64x64:rate=5:duration=1",
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                "libx264",
                "-y",
            ])
            .arg(&input_path)
            .output()
            .unwrap();
        if !generated.status.success() {
            let _ = std::fs::remove_dir_all(&root);
            return;
        }
        let video = std::fs::read(&input_path).unwrap();
        crate::video::validate_video(&video).unwrap();

        for level in [8u8, 17, 26] {
            let mut encoded = Vec::new();
            compress_carbon(&mut encoded, &video, level).unwrap();
            let header = DtxHeader::read(&mut Cursor::new(encoded.as_slice())).unwrap();
            assert!(header.is_carbon());
            let restored = decompress(&mut Cursor::new(encoded), None).unwrap();
            crate::video::validate_video(&restored).unwrap();
            assert_ne!(restored, video, "Carbón nivel {level} debe ser con pérdida");
        }
        assert!(compress_carbon(&mut Vec::new(), &video, 7).is_err());
        assert!(compress_carbon(&mut Vec::new(), &video, 27).is_err());
        assert!(compress_carbon(&mut Vec::new(), b"not a video", 17).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_legacy_protium_and_tritium_versions() {
        let data = b"legacy profile".repeat(20);
        for (version, level) in [(8, 22), (9, 1)] {
            let payload = zstd_encode(&data, level).unwrap();
            let header = DtxHeader {
                version,
                orig_size: data.len() as u64,
                tokenizer_size: 0,
                payload_size: payload.len() as u32,
                crc32: compute_crc32(&data),
                flags: 0,
            };
            let mut encoded = Vec::new();
            header.write(&mut encoded).unwrap();
            encoded.extend_from_slice(&payload);
            assert_eq!(decompress(&mut Cursor::new(encoded), None).unwrap(), data);
        }
    }
}
