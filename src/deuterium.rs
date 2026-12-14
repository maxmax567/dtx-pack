// Deuterium (Rust, desde 0, opcion A)
// BWT + MTF + RLE + Range Coder orden 1, por bloques de 64 KB.
// Opcion B (ANS, etc.) queda para v7.
// No toca Aurora (C) ni FAST. FAST sigue siendo el por defecto en Comprimir.
use anyhow::{bail, Result};

pub const BLOCK_SIZE: usize = 65_536;
const ESC: u8 = 0xFF;

const HALF: u32 = 0x8000_0000;
const QUARTER: u32 = 0x4000_0000;
const THREE_QUARTER: u32 = 0xC000_0000;

// ---------- Formato Deuterium (payload dentro del .dtx) ----------
// u32 num_bloques
// por bloque: u32 orig_len, u32 primary, u32 rle_len, u32 coded_len, [coded]
pub fn deuterium_compress(data: &[u8]) -> Vec<u8> {
    if data.is_empty() {
        return 0u32.to_le_bytes().to_vec();
    }
    let mut out = Vec::new();
    let nblocks = ((data.len() + BLOCK_SIZE - 1) / BLOCK_SIZE) as u32;
    out.extend_from_slice(&nblocks.to_le_bytes());
    for chunk in data.chunks(BLOCK_SIZE) {
        let (bwt, primary) = bwt_encode(chunk);
        let mtf = mtf_encode(&bwt);
        let rle = rle_encode(&mtf);
        let coded = range_encode(&rle);
        out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
        out.extend_from_slice(&primary.to_le_bytes());
        out.extend_from_slice(&(rle.len() as u32).to_le_bytes());
        out.extend_from_slice(&(coded.len() as u32).to_le_bytes());
        out.extend_from_slice(&coded);
    }
    out
}

pub fn deuterium_decompress(payload: &[u8]) -> Result<Vec<u8>> {
    if payload.len() < 4 {
        bail!("Deuterium: payload demasiado corto, faltan 4 bytes de num_bloques");
    }
    let nblocks = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
    let mut pos = 4usize;
    let mut out = Vec::new();
    for _ in 0..nblocks {
        if payload.len() < pos + 16 {
            bail!("Deuterium: cabecera de bloque truncada");
        }
        let orig_len = u32::from_le_bytes(payload[pos..pos + 4].try_into().unwrap()) as usize;
        let primary = u32::from_le_bytes(payload[pos + 4..pos + 8].try_into().unwrap());
        let rle_len = u32::from_le_bytes(payload[pos + 8..pos + 12].try_into().unwrap()) as usize;
        let coded_len =
            u32::from_le_bytes(payload[pos + 12..pos + 16].try_into().unwrap()) as usize;
        pos += 16;
        if payload.len() < pos + coded_len {
            bail!(
                "Deuterium: bloque truncado, faltan {} bytes de coded",
                coded_len
            );
        }
        let coded = &payload[pos..pos + coded_len];
        pos += coded_len;
        let rle = range_decode(coded, rle_len)?;
        if rle.len() != rle_len {
            bail!(
                "Deuterium: rle_len no coincide: esperado {}, obtenido {}",
                rle_len,
                rle.len()
            );
        }
        let mtf = rle_decode(&rle)?;
        if mtf.len() != orig_len {
            bail!(
                "Deuterium: tras RLE, esperado {} bytes, obtenido {}",
                orig_len,
                mtf.len()
            );
        }
        let bwt = mtf_decode(&mtf);
        let block = bwt_decode(&bwt, primary);
        if block.len() != orig_len {
            bail!(
                "Deuterium: tras BWT inverso, esperado {} bytes, obtenido {}",
                orig_len,
                block.len()
            );
        }
        out.extend_from_slice(&block);
    }
    if pos != payload.len() {
        bail!(
            "Deuterium: sobran {} bytes al final del payload",
            payload.len() - pos
        );
    }
    Ok(out)
}

// ---------- BWT: SA por duplicacion con counting sort (ciclico) ----------
fn counting_sort(sa: &mut Vec<usize>, rank: &[i32], k: usize, n: usize, first: bool) {
    let max_rank = *rank.iter().max().unwrap() as usize;
    let mut cnt = vec![0usize; max_rank + 1];
    for &idx in sa.iter() {
        let key = if first {
            rank[idx] as usize
        } else {
            rank[(idx + k) % n] as usize
        };
        cnt[key] += 1;
    }
    let mut sum = 0usize;
    for c in cnt.iter_mut() {
        let t = *c;
        *c = sum;
        sum += t;
    }
    let mut new_sa = vec![0usize; n];
    for &idx in sa.iter() {
        let key = if first {
            rank[idx] as usize
        } else {
            rank[(idx + k) % n] as usize
        };
        new_sa[cnt[key]] = idx;
        cnt[key] += 1;
    }
    *sa = new_sa;
}

pub fn bwt_encode(block: &[u8]) -> (Vec<u8>, u32) {
    let n = block.len();
    if n == 0 {
        return (Vec::new(), 0);
    }
    if n == 1 {
        return (vec![block[0]], 0);
    }
    let mut sa: Vec<usize> = (0..n).collect();
    let mut rank: Vec<i32> = block.iter().map(|&b| b as i32).collect();
    let mut tmp = vec![0i32; n];
    let mut k = 1usize;
    while k < n {
        counting_sort(&mut sa, &rank, k, n, false);
        counting_sort(&mut sa, &rank, k, n, true);
        tmp[sa[0]] = 0;
        let mut r = 0i32;
        for i in 1..n {
            let a = sa[i - 1];
            let b = sa[i];
            if rank[a] != rank[b] || rank[(a + k) % n] != rank[(b + k) % n] {
                r += 1;
            }
            tmp[b] = r;
        }
        rank.copy_from_slice(&tmp);
        if r as usize == n - 1 {
            break;
        }
        k <<= 1;
    }
    let mut bwt = vec![0u8; n];
    for i in 0..n {
        bwt[i] = block[(sa[i] + n - 1) % n];
    }
    let primary = sa.iter().position(|&x| x == 0).unwrap() as u32;
    (bwt, primary)
}

pub fn bwt_decode(bwt: &[u8], primary: u32) -> Vec<u8> {
    let n = bwt.len();
    if n == 0 {
        return Vec::new();
    }
    let mut count = [0usize; 256];
    for &b in bwt {
        count[b as usize] += 1;
    }
    let mut start = [0usize; 256];
    let mut sum = 0usize;
    for i in 0..256 {
        start[i] = sum;
        sum += count[i];
    }
    let mut cur = [0usize; 256];
    let mut lf = vec![0usize; n];
    for (i, &b) in bwt.iter().enumerate() {
        let bi = b as usize;
        lf[i] = start[bi] + cur[bi];
        cur[bi] += 1;
    }
    let mut out = vec![0u8; n];
    let mut row = primary as usize;
    for i in (0..n).rev() {
        out[i] = bwt[row];
        row = lf[row];
    }
    out
}

// ---------- MTF ----------
fn mtf_encode(data: &[u8]) -> Vec<u8> {
    let mut list: Vec<u8> = (0..=255u8).collect();
    let mut out = Vec::with_capacity(data.len());
    for &b in data {
        let idx = list.iter().position(|&x| x == b).unwrap();
        out.push(idx as u8);
        list.remove(idx);
        list.insert(0, b);
    }
    out
}

fn mtf_decode(data: &[u8]) -> Vec<u8> {
    let mut list: Vec<u8> = (0..=255u8).collect();
    let mut out = Vec::with_capacity(data.len());
    for &idx in data {
        let b = list[idx as usize];
        out.push(b);
        list.remove(idx as usize);
        list.insert(0, b);
    }
    out
}

// ---------- RLE con escape ----------
// Literales: byte tal cual, excepto ESC que se dobla (ESC, ESC).
// Racha de no-ESC con L>=4: ESC, v, varint(L).
// Rachas de ESC nunca se codifican como racha, siempre como literales doblados,
// asi el decodificador no confunde ESC, ESC (literal) con ESC, v (racha).
fn rle_encode(mtf: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(mtf.len());
    let mut i = 0usize;
    let n = mtf.len();
    while i < n {
        let v = mtf[i];
        let mut j = i;
        while j < n && mtf[j] == v {
            j += 1;
        }
        let len = j - i;
        if v == ESC {
            for _ in 0..len {
                out.push(ESC);
                out.push(ESC);
            }
        } else if len < 4 {
            for _ in 0..len {
                out.push(v);
            }
        } else {
            out.push(ESC);
            out.push(v);
            // varint LEB128
            let mut x = len as u32;
            loop {
                let b = (x & 0x7F) as u8;
                x >>= 7;
                if x != 0 {
                    out.push(b | 0x80);
                } else {
                    out.push(b);
                    break;
                }
            }
        }
        i = j;
    }
    out
}

fn rle_decode(rle: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let n = rle.len();
    while i < n {
        let b = rle[i];
        if b != ESC {
            out.push(b);
            i += 1;
        } else {
            if i + 1 >= n {
                bail!("Deuterium RLE: ESC al final sin segundo byte");
            }
            let b2 = rle[i + 1];
            if b2 == ESC {
                out.push(ESC);
                i += 2;
            } else {
                let v = b2;
                i += 2;
                let mut len: u32 = 0;
                let mut shift = 0u32;
                loop {
                    if i >= n {
                        bail!("Deuterium RLE: varint truncado");
                    }
                    let bb = rle[i];
                    i += 1;
                    len |= ((bb & 0x7F) as u32) << shift;
                    shift += 7;
                    if bb & 0x80 == 0 {
                        break;
                    }
                    if shift > 28 {
                        bail!("Deuterium RLE: varint demasiado largo");
                    }
                }
                if len < 4 {
                    bail!("Deuterium RLE: racha con len {} < 4, corrupto", len);
                }
                for _ in 0..len {
                    out.push(v);
                }
            }
        }
    }
    Ok(out)
}

// ---------- Range Coder orden 1 (aritmetico por bits) ----------
struct Order1Model {
    freq: [[u32; 256]; 257],
    total: [u32; 257],
}

impl Order1Model {
    fn new() -> Self {
        Self {
            freq: [[1u32; 256]; 257],
            total: [256u32; 257],
        }
    }
    fn cum(&self, ctx: usize, sym: usize) -> (u32, u32, u32) {
        let f = &self.freq[ctx];
        let mut low = 0u32;
        for i in 0..sym {
            low += f[i];
        }
        (low, low + f[sym], self.total[ctx])
    }
    fn update(&mut self, ctx: usize, sym: usize) {
        self.freq[ctx][sym] += 1;
        self.total[ctx] += 1;
        if self.total[ctx] >= 16384 {
            let mut tot = 0u32;
            for i in 0..256 {
                self.freq[ctx][i] = (self.freq[ctx][i] + 1) / 2;
                tot += self.freq[ctx][i];
            }
            self.total[ctx] = tot;
        }
    }
}

struct BitWriter {
    out: Vec<u8>,
    cur: u8,
    nbits: u8,
}
impl BitWriter {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            cur: 0,
            nbits: 0,
        }
    }
    fn write_bit(&mut self, bit: u32) {
        self.cur = (self.cur << 1) | (bit as u8 & 1);
        self.nbits += 1;
        if self.nbits == 8 {
            self.out.push(self.cur);
            self.cur = 0;
            self.nbits = 0;
        }
    }
    fn flush(mut self) -> Vec<u8> {
        if self.nbits > 0 {
            self.cur <<= 8 - self.nbits;
            self.out.push(self.cur);
        }
        self.out
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_pos: u8,
}
impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_pos: 0,
        }
    }
    fn read_bit(&mut self) -> u32 {
        if self.byte_pos >= self.data.len() {
            return 0;
        }
        let b = (self.data[self.byte_pos] >> (7 - self.bit_pos)) & 1;
        self.bit_pos += 1;
        if self.bit_pos == 8 {
            self.bit_pos = 0;
            self.byte_pos += 1;
        }
        b as u32
    }
}

fn range_encode(rle: &[u8]) -> Vec<u8> {
    let mut model = Order1Model::new();
    let mut low: u32 = 0;
    let mut high: u32 = 0xFFFF_FFFF;
    let mut pending: u32 = 0;
    let mut w = BitWriter::new();
    let mut ctx = 256usize;
    for &sym in rle {
        let (low_cum, high_cum, total) = model.cum(ctx, sym as usize);
        let range = high as u64 - low as u64 + 1;
        high = (low as u64 + range * high_cum as u64 / total as u64 - 1) as u32;
        low = (low as u64 + range * low_cum as u64 / total as u64) as u32;
        loop {
            if high < HALF {
                w.write_bit(0);
                while pending > 0 {
                    w.write_bit(1);
                    pending -= 1;
                }
                low = low.wrapping_shl(1);
                high = high.wrapping_shl(1) | 1;
            } else if low >= HALF {
                w.write_bit(1);
                while pending > 0 {
                    w.write_bit(0);
                    pending -= 1;
                }
                low = low.wrapping_sub(HALF).wrapping_shl(1);
                high = high.wrapping_sub(HALF).wrapping_shl(1) | 1;
            } else if low >= QUARTER && high < THREE_QUARTER {
                pending += 1;
                low = low.wrapping_sub(QUARTER).wrapping_shl(1);
                high = high.wrapping_sub(QUARTER).wrapping_shl(1) | 1;
            } else {
                break;
            }
        }
        model.update(ctx, sym as usize);
        ctx = sym as usize;
    }
    pending += 1;
    if low < QUARTER {
        w.write_bit(0);
        while pending > 0 {
            w.write_bit(1);
            pending -= 1;
        }
    } else {
        w.write_bit(1);
        while pending > 0 {
            w.write_bit(0);
            pending -= 1;
        }
    }
    w.flush()
}

fn range_decode(coded: &[u8], n_syms: usize) -> Result<Vec<u8>> {
    let mut model = Order1Model::new();
    let mut reader = BitReader::new(coded);
    let mut low: u32 = 0;
    let mut high: u32 = 0xFFFF_FFFF;
    let mut code: u32 = 0;
    for _ in 0..32 {
        code = (code << 1) | reader.read_bit();
    }
    let mut out = Vec::with_capacity(n_syms);
    let mut ctx = 256usize;
    for _ in 0..n_syms {
        let total = model.total[ctx];
        let range = high as u64 - low as u64 + 1;
        let value = ((code.wrapping_sub(low).wrapping_add(1) as u64 * total as u64)
            .saturating_sub(1)
            / range) as u32;
        let mut cum = 0u32;
        let mut sym = 255usize;
        let mut low_cum = 0u32;
        let mut high_cum = 0u32;
        for s in 0..256 {
            let f = model.freq[ctx][s];
            if value < cum + f {
                sym = s;
                low_cum = cum;
                high_cum = cum + f;
                break;
            }
            cum += f;
        }
        high = (low as u64 + range * high_cum as u64 / total as u64 - 1) as u32;
        low = (low as u64 + range * low_cum as u64 / total as u64) as u32;
        loop {
            if high < HALF {
                low = low.wrapping_shl(1);
                high = high.wrapping_shl(1) | 1;
                code = (code.wrapping_shl(1)) | reader.read_bit();
            } else if low >= HALF {
                low = low.wrapping_sub(HALF).wrapping_shl(1);
                high = high.wrapping_sub(HALF).wrapping_shl(1) | 1;
                code = (code.wrapping_sub(HALF).wrapping_shl(1)) | reader.read_bit();
            } else if low >= QUARTER && high < THREE_QUARTER {
                low = low.wrapping_sub(QUARTER).wrapping_shl(1);
                high = high.wrapping_sub(QUARTER).wrapping_shl(1) | 1;
                code = (code.wrapping_sub(QUARTER).wrapping_shl(1)) | reader.read_bit();
            } else {
                break;
            }
        }
        out.push(sym as u8);
        model.update(ctx, sym);
        ctx = sym;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bwt_roundtrip() {
        for txt in [
            b"banana".as_slice(),
            b"aaaaaa",
            b"abracadabra",
            b"mississippi",
            b"hola mundo, esto es una prueba de DTX.\nSegunda linea.".as_slice(),
        ] {
            let (bwt, prim) = bwt_encode(txt);
            assert_eq!(bwt_decode(&bwt, prim), txt);
        }
    }
    #[test]
    fn full_roundtrip() {
        let cases: Vec<Vec<u8>> = vec![
            vec![],
            b"a".to_vec(),
            b"banana".repeat(100),
            b"el veloz murcielago hindu comia feliz cardillo y kiwi. ".repeat(200),
            (0..256u16)
                .map(|i| (i % 256) as u8)
                .collect::<Vec<u8>>()
                .repeat(4),
            vec![0u8; 5000],
            b"Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(500),
        ];
        for c in cases {
            let comp = deuterium_compress(&c);
            let back = deuterium_decompress(&comp).unwrap();
            assert_eq!(back, c);
        }
    }
}
