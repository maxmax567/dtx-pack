use anyhow::{anyhow, bail, Context, Result};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::rngs::OsRng;
use rand::RngCore;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"HELIUM01";
const SALT_SIZE: usize = 16;
const NONCE_SIZE: usize = 24;
const HEADER_SIZE: usize = MAGIC.len() + 1 + SALT_SIZE + NONCE_SIZE;
const KEY_PREFIX: &[u8] = b"DTX-HELIUM-KEY-1:";
const KEY_SIZE: usize = 32;
const AUTH_TAG_SIZE: usize = 16;

/// Generate a random 256-bit key and write it as a new, non-overwriting key file.
pub fn generate_key(path: &Path) -> Result<()> {
    let mut key = Zeroizing::new([0u8; KEY_SIZE]);
    OsRng.fill_bytes(&mut *key);
    let mut encoded = Zeroizing::new([0u8; KEY_SIZE * 2]);
    for (i, byte) in key.iter().enumerate() {
        encoded[i * 2] = hex_digit(byte >> 4);
        encoded[i * 2 + 1] = hex_digit(byte & 0x0f);
    }

    #[cfg(unix)]
    let options = {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        options
    };
    #[cfg(not(unix))]
    let options = {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        options
    };

    let mut file = options.open(path).with_context(|| {
        format!(
            "No se pudo crear la llave {} (no se sobrescribe una existente)",
            path.display()
        )
    })?;
    if let Err(error) = file
        .write_all(KEY_PREFIX)
        .and_then(|_| file.write_all(&encoded[..]))
        .and_then(|_| file.write_all(b"\n"))
        .and_then(|_| file.sync_all())
    {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error)
            .with_context(|| format!("No se pudo guardar la llave {}", path.display()));
    }
    Ok(())
}

/// Read a generated Helium key. Supports the versioned key-file format and 64-character hex.
pub fn load_key(path: &Path) -> Result<Zeroizing<[u8; KEY_SIZE]>> {
    let contents = Zeroizing::new(
        fs::read(path).with_context(|| format!("No se pudo leer la llave {}", path.display()))?,
    );
    let text = std::str::from_utf8(&contents)
        .map_err(|_| anyhow!("La llave Helium debe ser hexadecimal UTF-8"))?;
    let text = text.trim();
    let hex = text
        .strip_prefix(std::str::from_utf8(KEY_PREFIX).unwrap())
        .unwrap_or(text);
    if hex.len() != KEY_SIZE * 2 {
        bail!("Llave Helium inválida: se esperan 32 bytes (64 caracteres hexadecimales)");
    }
    let mut key = Zeroizing::new([0u8; KEY_SIZE]);
    for (i, pair) in hex.as_bytes().chunks_exact(2).enumerate() {
        let high = parse_hex(pair[0])
            .ok_or_else(|| anyhow!("Llave Helium inválida: formato hexadecimal"))?;
        let low = parse_hex(pair[1])
            .ok_or_else(|| anyhow!("Llave Helium inválida: formato hexadecimal"))?;
        key[i] = (high << 4) | low;
    }
    Ok(key)
}

/// Encrypt bytes in the standalone .helium format. This does not compress the input.
pub fn encrypt(data: &[u8], key: &[u8; KEY_SIZE], level: u8) -> Result<Vec<u8>> {
    validate_level(level)?;
    let mut salt = [0u8; SALT_SIZE];
    let mut nonce = [0u8; NONCE_SIZE];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce);

    let mut header = Vec::with_capacity(HEADER_SIZE);
    header.extend_from_slice(MAGIC);
    header.push(level);
    header.extend_from_slice(&salt);
    header.extend_from_slice(&nonce);

    let derived = derive_key(key, &salt, level)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&derived[..])
        .map_err(|_| anyhow!("No se pudo inicializar XChaCha20-Poly1305"))?;
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: data,
                aad: &header,
            },
        )
        .map_err(|_| anyhow!("No se pudo cifrar el archivo"))?;

    header.extend_from_slice(&ciphertext);
    Ok(header)
}

/// Decrypt and authenticate a complete .helium file before returning any plaintext.
pub fn decrypt(file: &[u8], key: &[u8; KEY_SIZE]) -> Result<Vec<u8>> {
    if file.len() < HEADER_SIZE + AUTH_TAG_SIZE {
        bail!("Archivo Helium truncado o inválido");
    }
    if &file[..MAGIC.len()] != MAGIC {
        bail!("El archivo no tiene la firma de Helium (HELIUM01)");
    }
    let level = file[MAGIC.len()];
    validate_level(level)?;
    let salt_start = MAGIC.len() + 1;
    let salt_end = salt_start + SALT_SIZE;
    let nonce_end = salt_end + NONCE_SIZE;
    let salt: &[u8; SALT_SIZE] = file[salt_start..salt_end]
        .try_into()
        .map_err(|_| anyhow!("Salt Helium inválido"))?;
    let nonce = XNonce::from_slice(&file[salt_end..nonce_end]);
    let derived = derive_key(key, salt, level)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&derived[..])
        .map_err(|_| anyhow!("No se pudo inicializar XChaCha20-Poly1305"))?;
    cipher
        .decrypt(
            nonce,
            Payload {
                msg: &file[HEADER_SIZE..],
                aad: &file[..HEADER_SIZE],
            },
        )
        .map_err(|_| {
            anyhow!("No se pudo autenticar o descifrar: llave incorrecta o archivo alterado")
        })
}

/// Ensure the output will not replace the input or the key file.
pub fn ensure_safe_output(input: &Path, key: &Path, output: &Path) -> Result<()> {
    let destination = canonical_destination(output)?;
    for protected in [input, key] {
        let protected_path = fs::canonicalize(protected)
            .with_context(|| format!("No se pudo resolver {}", protected.display()))?;
        if destination == protected_path {
            bail!("El archivo de salida no puede sobrescribir la entrada ni la llave");
        }
    }
    Ok(())
}

fn canonical_destination(path: &Path) -> Result<PathBuf> {
    if let Ok(canonical) = fs::canonicalize(path) {
        return Ok(canonical);
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| anyhow!("Ruta de salida inválida: {}", path.display()))?;
    Ok(fs::canonicalize(parent)?.join(name))
}

fn validate_level(level: u8) -> Result<()> {
    if !(3..=10).contains(&level) {
        bail!("Nivel Helium inválido: usa un valor de 3 a 10");
    }
    Ok(())
}

fn derive_key(
    key: &[u8; KEY_SIZE],
    salt: &[u8; SALT_SIZE],
    level: u8,
) -> Result<Zeroizing<[u8; KEY_SIZE]>> {
    let params = argon2_params(level)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut derived = Zeroizing::new([0u8; KEY_SIZE]);
    argon
        .hash_password_into(key, salt, &mut *derived)
        .map_err(|e| anyhow!("Error derivando llave con Argon2id: {e}"))?;
    Ok(derived)
}

fn argon2_params(level: u8) -> Result<Params> {
    validate_level(level)?;
    // Levels 3..10 progressively increase Argon2id's memory and pass count.
    // The authenticated cipher remains XChaCha20-Poly1305 with a 256-bit key.
    let memory_kib = u32::from(level) * 8 * 1024;
    Params::new(memory_kib, u32::from(level), 1, Some(KEY_SIZE))
        .map_err(|e| anyhow!("Parámetros Argon2id inválidos: {e}"))
}

fn hex_digit(value: u8) -> u8 {
    match value {
        0..=9 => b'0' + value,
        _ => b'a' + (value - 10),
    }
}

fn parse_hex(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_round_trip_and_authentication() {
        let data = b"Helium encrypts, it does not compress\0\xff".repeat(20);
        let key = [0x42u8; KEY_SIZE];
        let encoded = encrypt(&data, &key, 3).unwrap();
        assert_eq!(&encoded[..MAGIC.len()], MAGIC);
        assert_eq!(decrypt(&encoded, &key).unwrap(), data);

        let mut changed = encoded.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(decrypt(&changed, &key).is_err());
        assert!(decrypt(&encoded, &[0x43u8; KEY_SIZE]).is_err());
    }

    #[test]
    fn only_levels_three_through_ten_are_accepted() {
        for level in 3..=10 {
            assert!(argon2_params(level).is_ok());
        }
        assert!(argon2_params(2).is_err());
        assert!(argon2_params(11).is_err());
    }
}
