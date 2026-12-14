use anyhow::{anyhow, Result};
use std::path::Path;
use tokenizers::{
    models::bpe::{BpeTrainerBuilder, BPE},
    pre_tokenizers::byte_level::ByteLevel,
    AddedToken, NormalizerWrapper, Tokenizer, TokenizerBuilder,
};

/// Alias para compatibilidad: el main antiguo usaba `trainer::BpeTokenizer`,
/// que no existia y por eso no compilaba. Ahora si existe.
pub type BpeTokenizer = Tokenizer;

pub struct TrainerConfig {
    pub vocab_size: u32,
    pub min_frequency: u32,
}

impl Default for TrainerConfig {
    fn default() -> Self {
        Self {
            vocab_size: 100_000,
            min_frequency: 2,
        }
    }
}

pub fn load_tokenizer(path: &Path) -> Result<Tokenizer> {
    Tokenizer::from_file(path)
        .map_err(|e| anyhow!("Error cargando tokenizador {}: {}", path.display(), e))
}

pub fn save_tokenizer(tokenizer: &Tokenizer, path: &Path) -> Result<()> {
    tokenizer
        .save(path, false)
        .map_err(|e| anyhow!("Error guardando tokenizador {}: {}", path.display(), e))
}

pub fn train_bpe(corpus_dir: &Path, config: &TrainerConfig) -> Result<Tokenizer> {
    let mut files: Vec<_> = walkdir::WalkDir::new(corpus_dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter(|e| {
            e.path()
                .extension()
                .map(|ext| ext.to_string_lossy().eq_ignore_ascii_case("txt"))
                .unwrap_or(false)
        })
        .map(|e| e.path().to_string_lossy().to_string())
        .collect();
    files.sort();

    if files.is_empty() {
        anyhow::bail!(
            "No se encontraron archivos .txt en {}",
            corpus_dir.display()
        );
    }

    println!("Entrenando con {} archivos...", files.len());

    let mut trainer = BpeTrainerBuilder::new()
        .show_progress(true)
        .vocab_size(config.vocab_size as usize)
        .min_frequency(config.min_frequency as u64)
        .special_tokens(vec![
            AddedToken::from(String::from("<unk>"), true),
            AddedToken::from(String::from("<|endoftext|>"), true),
        ])
        .build();

    // BUG ORIGINAL: solo se ponia ByteLevel como pre-tokenizador.
    // Sin decoder, `decode()` devolvia los caracteres raros de ByteLevel
    // (G con punto, etc.) en vez del texto original, y el CRC fallaba siempre.
    // El ejemplo oficial pone ByteLevel tambien como post-processor y decoder.
    let mut tokenizer_impl =
        TokenizerBuilder::<BPE, NormalizerWrapper, ByteLevel, ByteLevel, ByteLevel>::new()
            .with_model(BPE::default())
            .with_pre_tokenizer(Some(ByteLevel::default()))
            .with_post_processor(Some(ByteLevel::default()))
            .with_decoder(Some(ByteLevel::default()))
            .build()
            .map_err(|e| anyhow!("Error construyendo tokenizador: {}", e))?;

    tokenizer_impl
        .train_from_files(&mut trainer, files)
        .map_err(|e| anyhow!("Error entrenando modelo: {}", e))?;

    let json = tokenizer_impl
        .to_string(false)
        .map_err(|e| anyhow!("Error serializando tokenizador: {}", e))?;
    let tokenizer = Tokenizer::from_bytes(json.as_bytes())
        .map_err(|e| anyhow!("Error cargando tokenizador entrenado: {}", e))?;

    println!(
        "Tokenizador listo: {} tokens",
        tokenizer.get_vocab_size(true)
    );
    Ok(tokenizer)
}
