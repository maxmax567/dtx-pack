use anyhow::{anyhow, bail, Context, Result};
use crc32fast::Hasher;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

const MAGIC: &[u8; 4] = b"DTXA";
const VERSION: u8 = 1;
const RAW_ENTRY: u8 = 1;
const MAX_PATH_BYTES: usize = 1024 * 1024;
const MAX_ENTRIES: u32 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
#[value(rename_all = "lower")]
pub enum Algorithm {
    Protium,
    Tritium,
    Deuterium,
}

impl Algorithm {
    fn id(self) -> u8 {
        match self {
            Self::Protium => 0,
            Self::Tritium => 1,
            Self::Deuterium => 2,
        }
    }

    fn from_id(id: u8) -> Result<Self> {
        match id {
            0 => Ok(Self::Protium),
            1 => Ok(Self::Tritium),
            2 => Ok(Self::Deuterium),
            _ => bail!("Algoritmo DTXA desconocido: {id}"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Protium => "Protium (zstd nivel 22, prioriza compresión)",
            Self::Tritium => "Tritium (zstd nivel 1, prioriza velocidad)",
            Self::Deuterium => "Deuterium (BWT + MTF + RLE + Range1)",
        }
    }
}

struct SourceEntry {
    source: PathBuf,
    archive_path: String,
}

/// Empaqueta varios archivos y/o directorios en un contenedor DTXA.
/// Los directorios se guardan relativos a su raíz; los archivos sueltos usan su nombre.
pub fn pack(inputs: &[PathBuf], output: &Path, algorithm: Algorithm) -> Result<(u64, u64, usize)> {
    if inputs.is_empty() {
        bail!("Indica al menos un archivo o directorio de entrada");
    }
    let mut entries = Vec::new();
    let mut names = HashSet::new();
    let output_canonical = fs::canonicalize(output).ok();

    for input in inputs {
        let meta =
            fs::metadata(input).with_context(|| format!("No se puede leer {}", input.display()))?;
        if meta.is_file() {
            if output_canonical
                .as_ref()
                .is_some_and(|out| fs::canonicalize(input).ok().as_ref() == Some(out))
            {
                bail!(
                    "El archivo de salida coincide con una entrada: {}",
                    input.display()
                );
            }
            let name = input
                .file_name()
                .ok_or_else(|| anyhow!("La entrada no tiene nombre: {}", input.display()))?;
            add_source(
                &mut entries,
                &mut names,
                input.clone(),
                name.to_string_lossy().into_owned(),
            )?;
        } else if meta.is_dir() {
            for item in WalkDir::new(input).follow_links(false) {
                let item =
                    item.with_context(|| format!("Error recorriendo {}", input.display()))?;
                if !item.file_type().is_file() {
                    continue;
                }
                let source = item.path().to_path_buf();
                if output_canonical
                    .as_ref()
                    .is_some_and(|out| fs::canonicalize(&source).ok().as_ref() == Some(out))
                {
                    continue;
                }
                let relative = source.strip_prefix(input)?;
                let archive_path = relative
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                add_source(&mut entries, &mut names, source, archive_path)?;
            }
        } else {
            bail!(
                "La entrada no es un archivo normal ni un directorio: {}",
                input.display()
            );
        }
    }

    if entries.is_empty() {
        bail!("No hay archivos que empaquetar");
    }
    if entries.len() > MAX_ENTRIES as usize {
        bail!("Demasiados archivos: máximo {MAX_ENTRIES}");
    }

    let mut writer =
        File::create(output).with_context(|| format!("No se puede crear {}", output.display()))?;
    writer.write_all(MAGIC)?;
    writer.write_all(&[VERSION, algorithm.id()])?;
    writer.write_all(&(entries.len() as u32).to_le_bytes())?;

    let mut total_original = 0u64;
    let mut total_archive = 10u64;
    for entry in &entries {
        let data = fs::read(&entry.source)
            .with_context(|| format!("No se puede leer {}", entry.source.display()))?;
        let compressed = compress_entry(&data, algorithm)?;
        let (payload, flags) = if compressed.len() >= data.len() {
            (data.as_slice(), RAW_ENTRY)
        } else {
            (compressed.as_slice(), 0)
        };
        let path_bytes = entry.archive_path.as_bytes();
        if path_bytes.len() > MAX_PATH_BYTES {
            bail!("Ruta demasiado larga en archivo: {}", entry.archive_path);
        }
        writer.write_all(&(path_bytes.len() as u32).to_le_bytes())?;
        writer.write_all(path_bytes)?;
        writer.write_all(&(data.len() as u64).to_le_bytes())?;
        writer.write_all(&(payload.len() as u64).to_le_bytes())?;
        writer.write_all(&crc32(&data).to_le_bytes())?;
        writer.write_all(&[flags])?;
        writer.write_all(payload)?;
        total_original = total_original.saturating_add(data.len() as u64);
        total_archive = total_archive
            .saturating_add(4 + path_bytes.len() as u64 + 8 + 8 + 4 + 1)
            .saturating_add(payload.len() as u64);
    }
    writer.flush()?;
    Ok((total_original, total_archive, entries.len()))
}

fn add_source(
    entries: &mut Vec<SourceEntry>,
    names: &mut HashSet<String>,
    source: PathBuf,
    archive_path: String,
) -> Result<()> {
    validate_archive_path(&archive_path)?;
    if !names.insert(archive_path.clone()) {
        bail!("Dos entradas producirían la misma ruta dentro del archivo: {archive_path}");
    }
    entries.push(SourceEntry {
        source,
        archive_path,
    });
    Ok(())
}

fn compress_entry(data: &[u8], algorithm: Algorithm) -> Result<Vec<u8>> {
    match algorithm {
        Algorithm::Protium => zstd::bulk::compress(data, 22)
            .map_err(|e| anyhow!("Error comprimiendo con Protium/zstd: {e}")),
        Algorithm::Tritium => zstd::bulk::compress(data, 1)
            .map_err(|e| anyhow!("Error comprimiendo con Tritium/zstd: {e}")),
        Algorithm::Deuterium => Ok(crate::deuterium::deuterium_compress(data)),
    }
}

fn decompress_entry(data: &[u8], expected_size: usize, algorithm: Algorithm) -> Result<Vec<u8>> {
    match algorithm {
        Algorithm::Protium | Algorithm::Tritium => zstd::bulk::decompress(data, expected_size)
            .map_err(|e| anyhow!("Error descomprimiendo DTXA con zstd: {e}")),
        Algorithm::Deuterium => crate::deuterium::deuterium_decompress(data),
    }
}

/// Extrae un DTXA en un directorio, rechazando rutas absolutas y traversal (`..`).
pub fn unpack(input: &Path, output_dir: &Path) -> Result<(u64, usize, Algorithm)> {
    let mut reader =
        File::open(input).with_context(|| format!("No se puede abrir {}", input.display()))?;
    let mut magic = [0u8; 4];
    reader.read_exact(&mut magic)?;
    if &magic != MAGIC {
        bail!("El archivo no es un contenedor DTXA");
    }
    let mut small = [0u8; 1];
    reader.read_exact(&mut small)?;
    if small[0] != VERSION {
        bail!("Versión DTXA no soportada: {}", small[0]);
    }
    reader.read_exact(&mut small)?;
    let algorithm = Algorithm::from_id(small[0])?;
    let count = read_u32(&mut reader)?;
    if count == 0 || count > MAX_ENTRIES {
        bail!("Número de archivos DTXA inválido: {count}");
    }

    fs::create_dir_all(output_dir)
        .with_context(|| format!("No se puede crear {}", output_dir.display()))?;
    let root = fs::canonicalize(output_dir)?;
    let mut total_written = 0u64;
    let mut names = HashSet::new();

    for _ in 0..count {
        let path_len = read_u32(&mut reader)? as usize;
        if path_len == 0 || path_len > MAX_PATH_BYTES {
            bail!("Longitud de ruta DTXA inválida: {path_len}");
        }
        let mut path_bytes = vec![0; path_len];
        reader.read_exact(&mut path_bytes)?;
        let archive_path =
            String::from_utf8(path_bytes).map_err(|e| anyhow!("Ruta no UTF-8 en DTXA: {e}"))?;
        validate_archive_path(&archive_path)?;
        if !names.insert(archive_path.clone()) {
            bail!("Ruta duplicada dentro del archivo: {archive_path}");
        }

        let original_size = read_u64(&mut reader)?;
        let payload_size = read_u64(&mut reader)?;
        let expected_crc = read_u32(&mut reader)?;
        reader.read_exact(&mut small)?;
        let flags = small[0];
        if flags & !RAW_ENTRY != 0 {
            bail!("Flags DTXA desconocidos para {archive_path}");
        }
        let original_len = usize::try_from(original_size)
            .map_err(|_| anyhow!("Archivo demasiado grande para este sistema: {archive_path}"))?;
        let payload_len = usize::try_from(payload_size)
            .map_err(|_| anyhow!("Payload demasiado grande para este sistema: {archive_path}"))?;
        let mut payload = vec![0; payload_len];
        reader
            .read_exact(&mut payload)
            .with_context(|| format!("Payload truncado: {archive_path}"))?;
        let data = if flags & RAW_ENTRY != 0 {
            if payload_len != original_len {
                bail!("Tamaño RAW no coincide: {archive_path}");
            }
            payload
        } else {
            decompress_entry(&payload, original_len, algorithm)
                .with_context(|| format!("Error en {archive_path}"))?
        };
        if data.len() != original_len {
            bail!("Tamaño descomprimido no coincide para {archive_path}");
        }
        if crc32(&data) != expected_crc {
            bail!("CRC32 no coincide para {archive_path}: archivo corrupto");
        }

        let relative = Path::new(&archive_path);
        let destination = root.join(relative);
        let parent = destination
            .parent()
            .ok_or_else(|| anyhow!("Ruta sin directorio: {archive_path}"))?;
        fs::create_dir_all(parent)?;
        let canonical_parent = fs::canonicalize(parent)?;
        if !canonical_parent.starts_with(&root) {
            bail!("La ruta sale del directorio de extracción: {archive_path}");
        }
        if fs::symlink_metadata(&destination).is_ok_and(|m| m.file_type().is_symlink()) {
            bail!("No se sobrescribe un enlace simbólico: {archive_path}");
        }
        fs::write(&destination, &data)
            .with_context(|| format!("No se puede escribir {}", destination.display()))?;
        total_written = total_written.saturating_add(data.len() as u64);
    }
    let mut trailing = [0u8; 1];
    if reader.read(&mut trailing)? != 0 {
        bail!("Sobran datos al final del contenedor DTXA");
    }
    Ok((total_written, count as usize, algorithm))
}

fn validate_archive_path(path: &str) -> Result<()> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path.contains('\0')
    {
        bail!("Ruta insegura o inválida en archivo: {path:?}");
    }
    let parsed = Path::new(path);
    if parsed
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        bail!("Ruta insegura en archivo: {path:?}");
    }
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        bail!("Ruta insegura en archivo: {path:?}");
    }
    Ok(())
}

fn crc32(data: &[u8]) -> u32 {
    let mut hasher = Hasher::new();
    hasher.update(data);
    hasher.finalize()
}

fn read_u32<R: Read>(r: &mut R) -> Result<u32> {
    let mut bytes = [0; 4];
    r.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u64<R: Read>(r: &mut R) -> Result<u64> {
    let mut bytes = [0; 8];
    r.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_dir() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("dtxa-test-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn roundtrip_multiple_files_each_profile() {
        for algorithm in [Algorithm::Protium, Algorithm::Tritium, Algorithm::Deuterium] {
            let root = test_dir();
            let input = root.join("input");
            fs::create_dir_all(input.join("nested")).unwrap();
            fs::write(input.join("hello.txt"), b"hola mundo ".repeat(200)).unwrap();
            fs::write(
                input.join("nested/data.bin"),
                (0..=255).cycle().take(4096).collect::<Vec<_>>(),
            )
            .unwrap();
            fs::write(input.join("empty"), []).unwrap();
            let archive = root.join("bundle.dtxa");
            let output = root.join("out");
            let (original, _packed, count) = pack(&[input], &archive, algorithm).unwrap();
            assert_eq!(count, 3);
            assert!(original > 0);
            let (written, extracted, used) = unpack(&archive, &output).unwrap();
            assert_eq!(written, original);
            assert_eq!(extracted, count);
            assert_eq!(used, algorithm);
            assert_eq!(
                fs::read(output.join("hello.txt")).unwrap(),
                b"hola mundo ".repeat(200)
            );
            assert_eq!(
                fs::read(output.join("nested/data.bin")).unwrap(),
                (0..=255).cycle().take(4096).collect::<Vec<_>>()
            );
            assert_eq!(fs::read(output.join("empty")).unwrap(), b"");
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn rejects_unsafe_names() {
        for name in [
            "../escape",
            "/absolute",
            "nested/../escape",
            "C:/escape",
            "nested\\escape",
        ] {
            assert!(validate_archive_path(name).is_err(), "accepted {name}");
        }
    }

    #[test]
    fn refuses_to_overwrite_a_single_file_input() {
        let root = test_dir();
        let input = root.join("source.bin");
        let original = b"preserve this source";
        fs::write(&input, original).unwrap();
        assert!(pack(&[input.clone()], &input, Algorithm::Tritium).is_err());
        assert_eq!(fs::read(&input).unwrap(), original);
        fs::remove_dir_all(root).unwrap();
    }
}
