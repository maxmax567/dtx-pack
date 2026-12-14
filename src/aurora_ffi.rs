// Envoltorio seguro para Aurora (C). No reescribe Aurora en Rust.
// Solo pasa Vec<u8> a C, copia el resultado y libera la memoria de C.
use anyhow::{bail, Result};

extern "C" {
    fn aurora_compress(
        in_ptr: *const u8,
        in_len: u32,
        out_ptr: *mut *mut u8,
        out_len: *mut u32,
    ) -> i32;
    fn aurora_decompress(
        in_ptr: *const u8,
        in_len: u32,
        out_ptr: *mut *mut u8,
        out_len: *mut u32,
    ) -> i32;
    fn aurora_free(ptr: *mut u8);
}

pub fn aurora_compress_bytes(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > u32::MAX as usize {
        bail!("Aurora: archivo mayor de 4 GB, su cabecera usa u32");
    }
    let mut out_ptr: *mut u8 = std::ptr::null_mut();
    let mut out_len: u32 = 0;
    let in_ptr = if data.is_empty() {
        std::ptr::null()
    } else {
        data.as_ptr()
    };
    let rc = unsafe { aurora_compress(in_ptr, data.len() as u32, &mut out_ptr, &mut out_len) };
    if rc != 0 {
        bail!("Aurora (C) error al comprimir: codigo {}", rc);
    }
    if out_ptr.is_null() {
        bail!("Aurora (C) devolvio puntero nulo al comprimir");
    }
    let out = unsafe { std::slice::from_raw_parts(out_ptr, out_len as usize).to_vec() };
    unsafe { aurora_free(out_ptr) };
    Ok(out)
}

pub fn aurora_decompress_bytes(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > u32::MAX as usize {
        bail!("Aurora: archivo mayor de 4 GB, su cabecera usa u32");
    }
    if data.len() < 6 {
        bail!("Aurora: payload demasiado corto, faltan 6 bytes de cabecera");
    }
    let mut out_ptr: *mut u8 = std::ptr::null_mut();
    let mut out_len: u32 = 0;
    let rc =
        unsafe { aurora_decompress(data.as_ptr(), data.len() as u32, &mut out_ptr, &mut out_len) };
    if rc != 0 {
        bail!("Aurora (C) error al descomprimir: codigo {}", rc);
    }
    if out_ptr.is_null() {
        bail!("Aurora (C) devolvio puntero nulo al descomprimir");
    }
    let out = unsafe { std::slice::from_raw_parts(out_ptr, out_len as usize).to_vec() };
    unsafe { aurora_free(out_ptr) };
    Ok(out)
}
