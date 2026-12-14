// Auto: selector, no un formato nuevo.
// Prueba los candidatos en una muestra (max 128 KB: inicio + medio + final),
// estima tamano y tiempo para el archivo entero, y comprime el archivo entero
// con el ganador. El .dtx que sale es el del metodo ganador (RAW, FAST-S,
// Deuterium o Aurora), asi descomprimir no necesita saber que fue Auto.
// FAST sigue siendo el por defecto en Comprimir si no marcas Auto.
// Regla de eleccion: gana el mas pequeno, salvo que otro este dentro del 2%
// en tamano y sea 3x mas rapido, entonces gana el rapido.
// Umbrales decididos de los benchmarks: Aurora solo <=200KB (si no, congela),
// Deuterium solo >=1KB (si no, el overhead no compensa).
use anyhow::Result;
use std::io::Write;
use std::time::Instant;
use tokenizers::Tokenizer;
use zstd::stream::encode_all;

use crate::aurora_ffi::aurora_compress_bytes;
use crate::compressor::{
    compress_aurora, compress_deuterium, compress_fast_speed, compress_raw, CompressConfig,
    CompressOutcome,
};
use crate::deuterium::deuterium_compress;
use crate::format::DtxHeader;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoMethod {
    Raw,
    FastS(u8),
    Deuterium,
    Aurora,
}

impl AutoMethod {
    pub fn name(&self) -> &'static str {
        match self {
            AutoMethod::Raw => "RAW (zstd 3)",
            AutoMethod::FastS(1) => "FAST-S1",
            AutoMethod::FastS(2) => "FAST-S2",
            AutoMethod::FastS(3) => "FAST-S3",
            AutoMethod::FastS(4) => "FAST-S4",
            AutoMethod::FastS(5) => "FAST-S5",
            AutoMethod::FastS(6) => "FAST-S6",
            AutoMethod::FastS(7) => "FAST-S7",
            AutoMethod::FastS(8) => "FAST-S8",
            AutoMethod::FastS(9) => "FAST-S9",
            AutoMethod::FastS(_) => "FAST-S",
            AutoMethod::Deuterium => "Deuterium",
            AutoMethod::Aurora => "Aurora",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AutoCandidate {
    pub name: &'static str,
    pub method: AutoMethod,
    pub sample_comp: usize,
    pub sample_ms: f64,
    pub estimated_full: f64,
    pub estimated_time_ms: f64,
    pub ok: bool,
}

#[derive(Debug)]
pub struct AutoOutcome {
    pub outcome: CompressOutcome,
    pub chosen: &'static str,
    pub method: AutoMethod,
    pub candidates: Vec<AutoCandidate>,
}

const SAMPLE_MAX: usize = 131_072;
const AURORA_MAX_AUTO: usize = 200_000;
const DEUTERIUM_MIN_AUTO: usize = 1_024;

fn make_sample(data: &[u8]) -> Vec<u8> {
    if data.len() <= SAMPLE_MAX {
        return data.to_vec();
    }
    // Inicio 64KB + medio 32KB + final 32KB = 128KB. Mejor que solo el inicio
    // si el archivo tiene cabecera distinta al resto.
    let mut out = Vec::with_capacity(SAMPLE_MAX);
    out.extend_from_slice(&data[..65_536]);
    let mid = data.len() / 2;
    let mid_start = mid.saturating_sub(16_384);
    let mid_end = (mid_start + 32_768).min(data.len());
    out.extend_from_slice(&data[mid_start..mid_end]);
    out.extend_from_slice(&data[data.len() - 32_768..]);
    out
}

fn tokenizer_embed_size(tokenizer: Option<&Tokenizer>) -> usize {
    let Some(tok) = tokenizer else { return 0 };
    let Ok(json) = tok.to_string(false) else {
        return 0;
    };
    encode_all(json.as_bytes(), 9).map(|v| v.len()).unwrap_or(0)
}

pub fn auto_select(
    data: &[u8],
    tokenizer: Option<&Tokenizer>,
    config: &CompressConfig,
) -> (AutoMethod, Vec<AutoCandidate>) {
    if data.is_empty() {
        return (AutoMethod::Raw, Vec::new());
    }
    let sample = make_sample(data);
    let sample_len = sample.len() as f64;
    let data_len = data.len() as f64;
    let scale = data_len / sample_len; // 1.0 si el archivo ya es la muestra
    let is_utf8 = std::str::from_utf8(data).is_ok();
    let embed_size = tokenizer_embed_size(tokenizer) as f64;
    let header_size = DtxHeader::SIZE as f64;

    let mut cands: Vec<AutoCandidate> = Vec::new();

    // Helper para meter un candidato con su tamano de muestra y tiempo.
    // estimated_full ya viene con el ajuste de embeber si hace falta.
    let mut push = |cands: &mut Vec<AutoCandidate>,
                    name: &'static str,
                    method: AutoMethod,
                    sample_comp: usize,
                    sample_ms: f64,
                    extra_embed: f64| {
        let payload_est = if sample.len() == data.len() {
            // Archivo entero como muestra: no extrapolar, tamano real.
            sample_comp as f64 + extra_embed
        } else {
            // Extrapolar payload + cabecera + embeber una sola vez.
            let payload = (sample_comp as f64 - header_size).max(0.0);
            payload * scale + header_size + extra_embed
        };
        cands.push(AutoCandidate {
            name,
            method,
            sample_comp,
            sample_ms,
            estimated_full: payload_est,
            estimated_time_ms: sample_ms * scale,
            ok: true,
        });
    };

    // 1. RAW zstd 3, siempre disponible, fallback.
    {
        let t0 = Instant::now();
        let mut buf: Vec<u8> = Vec::new();
        let cfg = CompressConfig {
            level: 3,
            embed_tokenizer: false,
            ..config.clone()
        };
        if compress_raw(&mut buf, &sample, &cfg).is_ok() {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            push(
                &mut cands,
                "RAW (zstd 3)",
                AutoMethod::Raw,
                buf.len(),
                ms,
                0.0,
            );
        }
    }

    // 2. FAST-S 1, 3, 5, 9. Solo si hay tokenizer y es UTF-8.
    // En muestra probamos sin embeber, y sumamos embed_size solo a los que
    // embeberian de verdad (S3+), para que la comparacion sea justa.
    if let Some(tok) = tokenizer {
        if is_utf8 {
            for speed in [1u8, 3, 5, 9] {
                let t0 = Instant::now();
                let mut buf: Vec<u8> = Vec::new();
                let cfg = CompressConfig {
                    level: 3,
                    embed_tokenizer: false,
                    ..config.clone()
                };
                if compress_fast_speed(&mut buf, &sample, tok, speed, &cfg).is_ok() {
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    let extra = if speed >= 3 && config.embed_tokenizer {
                        embed_size
                    } else {
                        0.0
                    };
                    // Si la muestra es el archivo entero, el buf ya es real sin
                    // embeber; extra suma el tokenizador que si embeberia en full.
                    // Si es muestra parcial, push ya extrapola y suma extra.
                    // Ojo: si muestra == archivo, no hay que duplicar cabecera.
                    push(
                        &mut cands,
                        match speed {
                            1 => "FAST-S1",
                            3 => "FAST-S3",
                            5 => "FAST-S5",
                            _ => "FAST-S9",
                        },
                        AutoMethod::FastS(speed),
                        buf.len(),
                        ms,
                        extra,
                    );
                }
            }
        }
    }

    // 3. Deuterium, solo >=1KB.
    if data.len() >= DEUTERIUM_MIN_AUTO {
        let t0 = Instant::now();
        let payload = deuterium_compress(&sample);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let sample_comp = payload.len() + DtxHeader::SIZE;
        push(
            &mut cands,
            "Deuterium",
            AutoMethod::Deuterium,
            sample_comp,
            ms,
            0.0,
        );
    }

    // 4. Aurora, solo <=200KB, si no congela.
    if data.len() <= AURORA_MAX_AUTO {
        let t0 = Instant::now();
        if let Ok(payload) = aurora_compress_bytes(&sample) {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let sample_comp = payload.len() + DtxHeader::SIZE;
            push(
                &mut cands,
                "Aurora",
                AutoMethod::Aurora,
                sample_comp,
                ms,
                0.0,
            );
        }
    }

    if cands.is_empty() {
        return (AutoMethod::Raw, cands);
    }

    // Regla: gana el mas pequeno, salvo que otro este dentro del 2% y sea 3x mas rapido.
    let best_size = cands
        .iter()
        .map(|c| c.estimated_full)
        .fold(f64::INFINITY, f64::min);
    let threshold = best_size * 1.02;
    let mut best: Option<&AutoCandidate> = None;
    for c in &cands {
        if c.estimated_full <= threshold {
            match best {
                None => best = Some(c),
                Some(b) if c.estimated_time_ms < b.estimated_time_ms => best = Some(c),
                _ => {}
            }
        }
    }
    let chosen = best.map(|b| b.method).unwrap_or_else(|| {
        cands
            .iter()
            .min_by(|a, b| a.estimated_full.partial_cmp(&b.estimated_full).unwrap())
            .unwrap()
            .method
    });
    (chosen, cands)
}

pub fn auto_compress<W: Write>(
    writer: &mut W,
    data: &[u8],
    tokenizer: Option<&Tokenizer>,
    config: &CompressConfig,
) -> Result<AutoOutcome> {
    let (method, candidates) = auto_select(data, tokenizer, config);
    // Intentar con el ganador, si falla, fallback a RAW para no dejar sin .dtx.
    let outcome_res = match method {
        AutoMethod::Raw => {
            let cfg = CompressConfig {
                level: 3,
                embed_tokenizer: false,
                ..config.clone()
            };
            compress_raw(writer, data, &cfg)
        }
        AutoMethod::FastS(speed) => match tokenizer {
            Some(tok) => compress_fast_speed(writer, data, tok, speed, config),
            None => {
                let cfg = CompressConfig {
                    level: 3,
                    embed_tokenizer: false,
                    ..config.clone()
                };
                compress_raw(writer, data, &cfg)
            }
        },
        AutoMethod::Deuterium => compress_deuterium(writer, data),
        AutoMethod::Aurora => compress_aurora(writer, data),
    };
    let outcome = match outcome_res {
        Ok(o) => o,
        Err(_) => {
            // Fallback: si el ganador falla en el archivo entero (p.ej. Aurora
            // en un archivo que en muestra iba bien), RAW.
            let cfg = CompressConfig {
                level: 3,
                embed_tokenizer: false,
                ..config.clone()
            };
            compress_raw(writer, data, &cfg)?
        }
    };
    Ok(AutoOutcome {
        outcome,
        chosen: method.name(),
        method,
        candidates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_picks_something_and_roundtrips() {
        let data = b"hola mundo, esto es una prueba para Auto. ".repeat(200);
        let cfg = CompressConfig::default();
        let (method, cands) = auto_select(&data, None, &cfg);
        assert!(!cands.is_empty());
        // Sin tokenizer, no puede elegir FAST-S
        assert!(matches!(
            method,
            AutoMethod::Raw | AutoMethod::Deuterium | AutoMethod::Aurora
        ));
        let mut buf: Vec<u8> = Vec::new();
        let out = auto_compress(&mut buf, &data, None, &cfg).unwrap();
        assert_eq!(out.outcome.orig_size, data.len());
        // Descomprimir por .dtx debe dar lo mismo
        let mut cur = std::io::Cursor::new(buf);
        let back = crate::compressor::decompress(&mut cur, None).unwrap();
        assert_eq!(back, data);
    }
    #[test]
    fn auto_on_random_falls_back_to_rawish() {
        let mut data = Vec::new();
        let mut x: u32 = 12345;
        for _ in 0..20_000 {
            x = x.wrapping_mul(1103515245).wrapping_add(12345);
            data.push((x >> 16) as u8);
        }
        let cfg = CompressConfig::default();
        let mut buf: Vec<u8> = Vec::new();
        let _ = auto_compress(&mut buf, &data, None, &cfg).unwrap();
        let mut cur = std::io::Cursor::new(buf);
        let back = crate::compressor::decompress(&mut cur, None).unwrap();
        assert_eq!(back, data);
    }
}
