#[cfg(feature = "gui")]
mod app;
mod archive;
mod audio;
mod aurora_ffi;
mod auto;
mod compressor;
mod deuterium;
mod format;
mod helium;
mod images;
mod trainer;
mod video;

use anyhow::{anyhow, Result};
#[cfg(not(feature = "gui"))]
use clap::CommandFactory;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use tokenizers::Tokenizer;

#[derive(Parser)]
#[command(
    name = "dtx",
    about = "DTX - Compresión de archivos lossless y con pérdida."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    #[cfg(feature = "gui")]
    /// Abrir la interfaz grafica (egui)
    Gui,
    Train {
        #[arg(short, long)]
        corpus: PathBuf,
        #[arg(short, long, default_value = "tokenizer.json")]
        output: PathBuf,
        #[arg(long, default_value = "100000")]
        vocab_size: u32,
    },
    Compress {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(short, long)]
        tokenizer: Option<PathBuf>,
        #[arg(short, long, default_value = "19")]
        level: i32,
        #[arg(long)]
        no_embed: bool,
        /// Usar Aurora (C, context-mixing). Ignora --tokenizer y --level.
        #[arg(long)]
        aurora: bool,
        /// Usar Deuterium (Rust, BWT+MTF+RLE+Range1). Ignora --tokenizer y --level.
        #[arg(long)]
        deuterium: bool,
        /// Usar Protium (zstd nivel 22, prioriza compresión).
        #[arg(long)]
        protium: bool,
        /// Usar Tritium (zstd nivel 1, prioriza velocidad).
        #[arg(long)]
        tritium: bool,
        /// Comprimir una imagen con el perfil lossless Lithium.
        #[arg(long)]
        lithium: bool,
        /// Esfuerzo Lithium 3..=13: prueba zstd 3 hasta el nivel y guarda el payload más pequeño.
        #[arg(long, default_value_t = 9, value_parser = clap::value_parser!(u8).range(3..=13))]
        lithium_level: u8,
        /// Comprimir un vídeo con Berilium, sin recodificar (restauración byte a byte).
        #[arg(long)]
        berilium: bool,
        /// Esfuerzo Berilium 5..=16: prueba zstd desde el nivel 5 hasta el elegido.
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u8).range(5..=16))]
        berilium_level: u8,
        /// Comprimir una imagen recodificándola con pérdida como JPEG mediante Boron.
        #[arg(long)]
        boron: bool,
        /// Nivel Boron 6..=21: 6 conserva más detalle; 21 pierde más.
        #[arg(long, default_value_t = 13, value_parser = clap::value_parser!(u8).range(6..=21))]
        boron_level: u8,
        /// Comprimir un vídeo recodificándolo con pérdida como H.264 mediante Carbón.
        #[arg(long)]
        carbon: bool,
        /// Nivel Carbón/CRF 8..=26: 8 conserva más calidad; 26 pierde mucho más.
        #[arg(long, default_value_t = 17, value_parser = clap::value_parser!(u8).range(8..=26))]
        carbon_level: u8,
        /// Comprimir audio con el perfil lossless Nitrogen.
        #[arg(long)]
        nitrogen: bool,
        /// Esfuerzo Nitrogen 3..=13: prueba zstd desde el nivel 3.
        #[arg(long, default_value_t = 9, value_parser = clap::value_parser!(u8).range(3..=13))]
        nitrogen_level: u8,
        /// Recodificar audio con pérdida como Opus mediante Oxygen.
        #[arg(long)]
        oxygen: bool,
        /// Bitrate objetivo Oxygen, entre 32 y 256 kbit/s.
        #[arg(long, default_value_t = 128, value_parser = clap::value_parser!(u16).range(32..=256))]
        oxygen_bitrate: u16,
        /// Usar FAST-S con nivel de velocidad 1..=9. 1 = mas rapido, 9 = mas comprime.
        /// Requiere --tokenizer (salvo que sea RAW). Ignora --level.
        #[arg(long)]
        fast_speed: Option<u8>,
        /// Usar Auto: prueba RAW, FAST-S1/3/5/9, Deuterium y Aurora en una muestra
        /// de 128KB y comprime con el ganador. Si se combina con otros flags,
        /// Auto tiene prioridad e ignora sus perfiles manuales.
        #[arg(long)]
        auto: bool,
    },
    /// Empaquetar varios archivos o directorios en un contenedor DTXA.
    Pack {
        #[arg(short, long, required = true, num_args = 1..)]
        input: Vec<PathBuf>,
        #[arg(short, long)]
        output: PathBuf,
        /// Perfil de compresión: protium, tritium o deuterium.
        #[arg(long, value_enum, default_value = "tritium")]
        algorithm: archive::Algorithm,
    },
    /// Extraer un contenedor DTXA a un directorio.
    Unpack {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    Decompress {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        /// Solo necesario si el .dtx se creo con --no-embed
        #[arg(long)]
        tokenizer: Option<PathBuf>,
    },
    /// Convertir una imagen raster a PNG, JPEG, WebP, BMP o TIFF.
    Convert {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, value_enum)]
        format: images::TargetFormat,
        /// Calidad JPEG entre 1 y 100 (solo afecta a --format jpeg).
        #[arg(long, default_value_t = 90, value_parser = clap::value_parser!(u8).range(1..=100))]
        quality: u8,
    },
    /// Cifrar y descifrar archivos con el formato autenticado Helium.
    Helium {
        #[command(subcommand)]
        command: HeliumCommands,
    },
    /// Medir compresión y restauración exacta (Berilium se añade para vídeo)
    Benchmark {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(long)]
        tokenizer: Option<PathBuf>,
    },
    /// Test rapido de Aurora (C): comprime y descomprime y compara byte a byte
    AuroraTest {
        #[arg(short, long)]
        input: PathBuf,
    },
    /// Test rapido de Auto: elige en muestra y comprueba ida y vuelta por .dtx
    AutoTest {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(short, long)]
        tokenizer: Option<PathBuf>,
    },
    /// Test rapido de Deuterium (Rust): comprime y descomprime y compara byte a byte
    DeuteriumTest {
        #[arg(short, long)]
        input: PathBuf,
    },
}

#[derive(Subcommand)]
enum HeliumCommands {
    /// Crear una llave aleatoria de 256 bits en un archivo nuevo.
    Keygen {
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Cifrar un archivo (sin comprimirlo).
    Encrypt {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        key: PathBuf,
        /// Coste de derivación Argon2id: nivel 3 a 10.
        #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u8).range(3..=10))]
        level: u8,
    },
    /// Descifrar y autenticar un archivo .helium.
    Decrypt {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        key: PathBuf,
    },
}

fn main() -> Result<()> {
    #[cfg(feature = "gui")]
    if std::env::args().len() <= 1 {
        return app::run_gui();
    }

    #[cfg(not(feature = "gui"))]
    if std::env::args().len() <= 1 {
        Cli::command().print_help()?;
        println!();
        return Ok(());
    }

    let cli = Cli::parse();

    match cli.command {
        #[cfg(feature = "gui")]
        Commands::Gui => app::run_gui(),

        Commands::Helium { command } => match command {
            HeliumCommands::Keygen { output } => {
                helium::generate_key(&output)?;
                println!("Llave Helium aleatoria creada en {}", output.display());
                Ok(())
            }
            HeliumCommands::Encrypt {
                input,
                output,
                key,
                level,
            } => {
                helium::ensure_safe_output(&input, &key, &output)?;
                let data = std::fs::read(&input)?;
                let secret = helium::load_key(&key)?;
                let encrypted = helium::encrypt(&data, &secret, level)?;
                std::fs::write(&output, &encrypted)?;
                println!(
                    "Helium cifrado (nivel {level}, sin compresión): {} -> {} bytes en {}",
                    data.len(),
                    encrypted.len(),
                    output.display()
                );
                Ok(())
            }
            HeliumCommands::Decrypt { input, output, key } => {
                helium::ensure_safe_output(&input, &key, &output)?;
                let encrypted = std::fs::read(&input)?;
                let secret = helium::load_key(&key)?;
                let data = helium::decrypt(&encrypted, &secret)?;
                std::fs::write(&output, &data)?;
                println!(
                    "Helium autenticado y descifrado: {} bytes -> {}",
                    data.len(),
                    output.display()
                );
                Ok(())
            }
        },

        Commands::Train {
            corpus,
            output,
            vocab_size,
        } => {
            println!("Entrenando tokenizador BPE...");
            let config = trainer::TrainerConfig {
                vocab_size,
                ..Default::default()
            };
            let tokenizer = trainer::train_bpe(&corpus, &config)?;
            trainer::save_tokenizer(&tokenizer, &output)?;
            println!("Tokenizador guardado en {}", output.display());
            Ok(())
        }

        Commands::Compress {
            input,
            output,
            tokenizer,
            level,
            no_embed,
            aurora,
            deuterium,
            protium,
            tritium,
            lithium,
            lithium_level,
            berilium,
            berilium_level,
            boron,
            boron_level,
            carbon,
            carbon_level,
            nitrogen,
            nitrogen_level,
            oxygen,
            oxygen_bitrate,
            fast_speed,
            auto,
        } => {
            let data = std::fs::read(&input)?;
            if auto {
                let tok_opt: Option<Tokenizer> = match &tokenizer {
                    Some(p) => Some(Tokenizer::from_file(p).map_err(|e| {
                        anyhow!("Error cargando tokenizador {}: {}", p.display(), e)
                    })?),
                    None => None,
                };
                let config = compressor::CompressConfig {
                    level,
                    embed_tokenizer: !no_embed,
                    ..Default::default()
                };
                let mut file = std::fs::File::create(&output)?;
                let out = crate::auto::auto_compress(&mut file, &data, tok_opt.as_ref(), &config)?;
                println!(
                    "Comprimido Auto -> {}: {} -> {} bytes ({:.1}%, {:.2}x)",
                    out.chosen,
                    out.outcome.orig_size,
                    out.outcome.comp_size,
                    out.outcome.comp_size as f64 / out.outcome.orig_size.max(1) as f64 * 100.0,
                    out.outcome.orig_size as f64 / out.outcome.comp_size.max(1) as f64
                );
                for cand in &out.candidates {
                    println!(
                        "  Auto candidato {}: est. {:.0} bytes, est. {:.1} ms",
                        cand.name, cand.estimated_full, cand.estimated_time_ms
                    );
                }
                return Ok(());
            }
            if oxygen {
                let mut file = std::fs::File::create(&output)?;
                let outcome = compressor::compress_oxygen(&mut file, &data, oxygen_bitrate)?;
                println!(
                    "Comprimido Oxygen a Opus ({oxygen_bitrate} kbit/s, con pérdida): {} -> {} bytes",
                    outcome.orig_size, outcome.comp_size
                );
                return Ok(());
            }
            if nitrogen {
                let mut file = std::fs::File::create(&output)?;
                let outcome = compressor::compress_nitrogen(&mut file, &data, nitrogen_level)?;
                println!(
                    "Comprimido Nitrogen esfuerzo {nitrogen_level} (audio lossless): {} -> {} bytes ({:.1}%, {:.2}x)",
                    outcome.orig_size,
                    outcome.comp_size,
                    outcome.comp_size as f64 / outcome.orig_size.max(1) as f64 * 100.0,
                    outcome.orig_size as f64 / outcome.comp_size.max(1) as f64
                );
                return Ok(());
            }
            if carbon {
                let mut file = std::fs::File::create(&output)?;
                let outcome = compressor::compress_carbon(&mut file, &data, carbon_level)?;
                println!(
                    "Comprimido Carbón nivel {carbon_level} (vídeo con pérdida, H.264/Matroska): {} -> {} bytes",
                    outcome.orig_size, outcome.comp_size
                );
                return Ok(());
            }
            if boron {
                let mut file = std::fs::File::create(&output)?;
                let outcome = compressor::compress_boron(&mut file, &data, boron_level)?;
                println!(
                    "Comprimido Boron nivel {boron_level} (imagen con pérdida, JPEG): {} -> {} bytes",
                    outcome.orig_size, outcome.comp_size
                );
                return Ok(());
            }
            if berilium {
                crate::video::validate_video(&data)?;
                let mut file = std::fs::File::create(&output)?;
                let outcome = compressor::compress_berilium(&mut file, &data, berilium_level)?;
                println!(
                    "Comprimido Berilium esfuerzo {berilium_level} (vídeo lossless): {} -> {} bytes ({:.1}%, {:.2}x)",
                    outcome.orig_size,
                    outcome.comp_size,
                    outcome.comp_size as f64 / outcome.orig_size.max(1) as f64 * 100.0,
                    outcome.orig_size as f64 / outcome.comp_size.max(1) as f64
                );
                return Ok(());
            }
            if lithium {
                let mut file = std::fs::File::create(&output)?;
                let outcome = compressor::compress_lithium(&mut file, &data, lithium_level)?;
                println!(
                    "Comprimido Lithium esfuerzo {lithium_level} (lossless): {} -> {} bytes ({:.1}%, {:.2}x)",
                    outcome.orig_size,
                    outcome.comp_size,
                    outcome.comp_size as f64 / outcome.orig_size.max(1) as f64 * 100.0,
                    outcome.orig_size as f64 / outcome.comp_size.max(1) as f64
                );
                return Ok(());
            }
            if aurora {
                let mut file = std::fs::File::create(&output)?;
                let outcome = compressor::compress_aurora(&mut file, &data)?;
                println!(
                    "Comprimido Aurora (C): {} -> {} bytes ({:.1}%, {:.2}x)",
                    outcome.orig_size,
                    outcome.comp_size,
                    outcome.comp_size as f64 / outcome.orig_size.max(1) as f64 * 100.0,
                    outcome.orig_size as f64 / outcome.comp_size.max(1) as f64
                );
                return Ok(());
            }
            if deuterium {
                let mut file = std::fs::File::create(&output)?;
                let outcome = compressor::compress_deuterium(&mut file, &data)?;
                println!(
                    "Comprimido Deuterium (Rust): {} -> {} bytes ({:.1}%, {:.2}x)",
                    outcome.orig_size,
                    outcome.comp_size,
                    outcome.comp_size as f64 / outcome.orig_size.max(1) as f64 * 100.0,
                    outcome.orig_size as f64 / outcome.comp_size.max(1) as f64
                );
                return Ok(());
            }
            if protium || tritium {
                let mut file = std::fs::File::create(&output)?;
                let outcome = if protium {
                    compressor::compress_protium(&mut file, &data)?
                } else {
                    compressor::compress_tritium(&mut file, &data)?
                };
                let profile = if protium { "Protium" } else { "Tritium" };
                println!(
                    "Comprimido {profile}: {} -> {} bytes ({:.1}%, {:.2}x)",
                    outcome.orig_size,
                    outcome.comp_size,
                    outcome.comp_size as f64 / outcome.orig_size.max(1) as f64 * 100.0,
                    outcome.orig_size as f64 / outcome.comp_size.max(1) as f64
                );
                return Ok(());
            }
            if let Some(speed) = fast_speed {
                let speed = speed.clamp(1, 9);
                // Sin tokenizer: RAW con el zstd del nivel, para que FAST-S1 siga
                // siendo util en binario.
                let Some(tok_path) = &tokenizer else {
                    let z = compressor::fast_speed_to_zstd(speed);
                    let config = compressor::CompressConfig {
                        level: z,
                        embed_tokenizer: false,
                        ..Default::default()
                    };
                    let mut file = std::fs::File::create(&output)?;
                    let outcome = compressor::compress_raw(&mut file, &data, &config)?;
                    println!(
                        "Comprimido FAST-S{} RAW (sin tokenizer): {} -> {} bytes",
                        speed, outcome.orig_size, outcome.comp_size
                    );
                    return Ok(());
                };
                let tok = Tokenizer::from_file(tok_path).map_err(|e| {
                    anyhow!("Error cargando tokenizador {}: {}", tok_path.display(), e)
                })?;
                let config = compressor::CompressConfig {
                    level,
                    embed_tokenizer: !no_embed,
                    ..Default::default()
                };
                let mut file = std::fs::File::create(&output)?;
                let outcome =
                    compressor::compress_fast_speed(&mut file, &data, &tok, speed, &config)?;
                println!(
                    "Comprimido {}: {} -> {} bytes ({:.1}%, {:.2}x) | tokens: {} | embebido: {}",
                    compressor::fast_speed_name(speed),
                    outcome.orig_size,
                    outcome.comp_size,
                    outcome.comp_size as f64 / outcome.orig_size.max(1) as f64 * 100.0,
                    outcome.orig_size as f64 / outcome.comp_size.max(1) as f64,
                    outcome.num_tokens,
                    outcome.embedded
                );
                return Ok(());
            }
            let tok_path = match &tokenizer {
                Some(p) => p.clone(),
                None => {
                    // Sin tokenizer: RAW
                    let config = compressor::CompressConfig {
                        level,
                        embed_tokenizer: !no_embed,
                        ..Default::default()
                    };
                    let mut file = std::fs::File::create(&output)?;
                    let outcome = compressor::compress_raw(&mut file, &data, &config)?;
                    println!(
                        "Comprimido RAW: {} -> {} bytes",
                        outcome.orig_size, outcome.comp_size
                    );
                    return Ok(());
                }
            };
            let tok = Tokenizer::from_file(&tok_path)
                .map_err(|e| anyhow!("Error cargando tokenizador {}: {}", tok_path.display(), e))?;
            let config = compressor::CompressConfig {
                level,
                embed_tokenizer: !no_embed,
                ..Default::default()
            };
            let mut file = std::fs::File::create(&output)?;
            let outcome = compressor::compress_fast(&mut file, &data, &tok, &config)?;
            let ratio = outcome.comp_size as f64 / outcome.orig_size.max(1) as f64 * 100.0;
            println!(
                "Comprimido: {} -> {} bytes ({:.1}%, {:.2}x) | tokens: {} | RAW: {} | embebido: {}",
                outcome.orig_size,
                outcome.comp_size,
                ratio,
                outcome.orig_size as f64 / outcome.comp_size.max(1) as f64,
                outcome.num_tokens,
                outcome.was_raw,
                outcome.embedded
            );
            if outcome.embedded {
                println!("Nota: el .dtx lleva el tokenizador dentro. Usa --no-embed para un archivo mas pequeno.");
            }
            Ok(())
        }

        Commands::Pack {
            input,
            output,
            algorithm,
        } => {
            let (original, packed, count) = archive::pack(&input, &output, algorithm)?;
            println!(
                "Empaquetados {count} archivos con {}: {original} -> {packed} bytes en {}",
                algorithm.label(),
                output.display()
            );
            Ok(())
        }

        Commands::Unpack { input, output } => {
            let (written, count, algorithm) = archive::unpack(&input, &output)?;
            println!(
                "Extraídos {count} archivos ({written} bytes) con {} en {}",
                algorithm.label(),
                output.display()
            );
            Ok(())
        }

        Commands::Decompress {
            input,
            output,
            tokenizer,
        } => {
            let mut file = std::fs::File::open(&input)?;
            let external: Option<Tokenizer> =
                match &tokenizer {
                    Some(p) => Some(Tokenizer::from_file(p).map_err(|e| {
                        anyhow!("Error cargando tokenizador {}: {}", p.display(), e)
                    })?),
                    None => None,
                };
            let data = compressor::decompress(&mut file, external.as_ref())?;
            std::fs::write(&output, &data)?;
            println!(
                "Descomprimido: {} bytes -> {}",
                data.len(),
                output.display()
            );
            Ok(())
        }

        Commands::Convert {
            input,
            output,
            format,
            quality,
        } => {
            images::convert_image(&input, &output, format, quality)?;
            println!(
                "Convertida {} -> {} ({})",
                input.display(),
                output.display(),
                format.label()
            );
            Ok(())
        }

        Commands::Benchmark { input, tokenizer } => {
            let data = std::fs::read(&input)?;
            let tok: Option<Tokenizer> =
                match &tokenizer {
                    Some(p) => Some(Tokenizer::from_file(p).map_err(|e| {
                        anyhow!("Error cargando tokenizador {}: {}", p.display(), e)
                    })?),
                    None => None,
                };
            let rows = compressor::run_benchmark(&data, tok.as_ref());
            println!(
                "Benchmark sobre {} bytes ({:.2} MB)",
                data.len(),
                data.len() as f64 / 1_000_000.0
            );
            for r in &rows {
                println!("{:<42} {:>8} bytes {:>5.1}%  comp {:>7.1} ms + decomp {:>7.1} ms = {:>5.1} MB/s  OK={}", r.name, r.comp_size, r.ratio_pct, r.comp_ms, r.decomp_ms, r.total_mb_s, r.ok);
            }
            Ok(())
        }

        Commands::AuroraTest { input } => {
            let data = std::fs::read(&input)?;
            println!("AuroraTest sobre {} bytes...", data.len());
            let comp = crate::aurora_ffi::aurora_compress_bytes(&data)?;
            println!(
                "Aurora comprime: {} -> {} bytes ({:.1}%)",
                data.len(),
                comp.len(),
                comp.len() as f64 / data.len().max(1) as f64 * 100.0
            );
            let back = crate::aurora_ffi::aurora_decompress_bytes(&comp)?;
            if back == data {
                println!("OK: ida y vuelta byte a byte identica (C directo, sin .dtx)");
            } else {
                anyhow::bail!("FALLO: la ida y vuelta con Aurora (C) no coincide");
            }
            Ok(())
        }

        Commands::AutoTest { input, tokenizer } => {
            let data = std::fs::read(&input)?;
            let tok_opt: Option<Tokenizer> =
                match &tokenizer {
                    Some(p) => Some(Tokenizer::from_file(p).map_err(|e| {
                        anyhow!("Error cargando tokenizador {}: {}", p.display(), e)
                    })?),
                    None => None,
                };
            println!("AutoTest sobre {} bytes...", data.len());
            let config = compressor::CompressConfig::default();
            let mut buf: Vec<u8> = Vec::new();
            let out = crate::auto::auto_compress(&mut buf, &data, tok_opt.as_ref(), &config)?;
            println!(
                "Auto eligio: {} ({} -> {} bytes)",
                out.chosen, out.outcome.orig_size, out.outcome.comp_size
            );
            for cand in &out.candidates {
                println!(
                    "  {}: muestra {} bytes en {:.1} ms, est. {:.0} bytes / {:.1} ms",
                    cand.name,
                    cand.sample_comp,
                    cand.sample_ms,
                    cand.estimated_full,
                    cand.estimated_time_ms
                );
            }
            let mut cur = std::io::Cursor::new(buf);
            let back = compressor::decompress(&mut cur, tok_opt.as_ref())?;
            if back == data {
                println!("OK: ida y vuelta por .dtx con Auto identica");
            } else {
                anyhow::bail!("FALLO: la ida y vuelta con Auto no coincide");
            }
            Ok(())
        }

        Commands::DeuteriumTest { input } => {
            let data = std::fs::read(&input)?;
            println!("DeuteriumTest sobre {} bytes...", data.len());
            let comp = crate::deuterium::deuterium_compress(&data);
            println!(
                "Deuterium comprime: {} -> {} bytes ({:.1}%)",
                data.len(),
                comp.len(),
                comp.len() as f64 / data.len().max(1) as f64 * 100.0
            );
            let back = crate::deuterium::deuterium_decompress(&comp)?;
            if back == data {
                println!("OK: ida y vuelta byte a byte identica (Rust directo, sin .dtx)");
            } else {
                anyhow::bail!("FALLO: la ida y vuelta con Deuterium no coincide");
            }
            // Y tambien por .dtx con CRC
            let mut buf: Vec<u8> = Vec::new();
            let outcome = compressor::compress_deuterium(&mut buf, &data)?;
            let mut cur = std::io::Cursor::new(buf);
            let back2 = compressor::decompress(&mut cur, None)?;
            if back2 != data {
                anyhow::bail!("FALLO: la ida y vuelta por .dtx con Deuterium no coincide");
            }
            println!(
                "OK: ida y vuelta por .dtx con CRC tambien identica ({} -> {} bytes .dtx)",
                outcome.orig_size, outcome.comp_size
            );
            Ok(())
        }
    }
}
