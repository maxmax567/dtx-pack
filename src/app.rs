use anyhow::{anyhow, Result};
use eframe::egui;
use std::path::{Path, PathBuf};
use tokenizers::Tokenizer;

use crate::{archive, compressor, trainer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Compress,
    Decompress,
    Helium,
    Archive,
    Convert,
    Train,
    Test,
    Benchmark,
}

pub struct DtxApp {
    tab: Tab,
    input: String,
    output: String,
    tokenizer_path: String,
    level: i32,
    embed: bool,
    corpus: String,
    vocab_size: String,
    test_text: String,
    test_info: String,
    last_info: String,
    log: String,
    bench_input: String,
    bench_result: String,
    use_aurora: bool,
    use_deuterium: bool,
    use_protium: bool,
    use_tritium: bool,
    use_lithium: bool,
    lithium_level: i32,
    use_berilium: bool,
    berilium_level: i32,
    use_boron: bool,
    boron_level: i32,
    use_carbon: bool,
    carbon_level: i32,
    use_nitrogen: bool,
    nitrogen_level: i32,
    use_oxygen: bool,
    oxygen_bitrate: i32,
    use_fast_speed: bool,
    use_auto: bool,
    fast_speed: i32,
    archive_input: String,
    archive_output: String,
    archive_extract: bool,
    archive_algorithm: archive::Algorithm,
    helium_input: String,
    helium_output: String,
    helium_key_path: String,
    helium_level: i32,
    helium_decrypt: bool,
    convert_input: String,
    convert_output: String,
    convert_format: crate::images::TargetFormat,
    jpeg_quality: u8,
    convert_batch: bool,
    convert_files: Vec<String>,
    convert_folder: String,
    convert_resize: bool,
    convert_max_width: u32,
    convert_max_height: u32,
}

impl Default for DtxApp {
    fn default() -> Self {
        Self {
            tab: Tab::Compress,
            input: String::new(),
            output: String::new(),
            tokenizer_path: String::new(),
            level: 19,
            embed: true,
            corpus: String::new(),
            vocab_size: "8000".to_string(),
            test_text: "Hola mundo, esto es una prueba de DTX.\nSegunda linea con acentos: aeiou."
                .to_string(),
            test_info: String::new(),
            last_info: String::new(),
            log: "DTX listo. Elige una pestana y un archivo.\n".to_string(),
            bench_input: String::new(),
            bench_result: String::new(),
            use_aurora: false,
            use_deuterium: false,
            use_protium: false,
            use_tritium: false,
            use_lithium: false,
            lithium_level: 9,
            use_berilium: false,
            berilium_level: 10,
            use_boron: false,
            boron_level: 13,
            use_carbon: false,
            carbon_level: 17,
            use_nitrogen: false,
            nitrogen_level: 9,
            use_oxygen: false,
            oxygen_bitrate: 128,
            use_fast_speed: false,
            use_auto: false,
            fast_speed: 3,
            archive_input: String::new(),
            archive_output: String::new(),
            archive_extract: false,
            archive_algorithm: archive::Algorithm::Tritium,
            helium_input: String::new(),
            helium_output: String::new(),
            helium_key_path: String::new(),
            helium_level: 3,
            helium_decrypt: false,
            convert_input: String::new(),
            convert_output: String::new(),
            convert_format: crate::images::TargetFormat::Png,
            jpeg_quality: 90,
            convert_batch: false,
            convert_files: Vec::new(),
            convert_folder: String::new(),
            convert_resize: false,
            convert_max_width: 1920,
            convert_max_height: 1080,
        }
    }
}

fn pick_file() -> Option<String> {
    rfd::FileDialog::new()
        .pick_file()
        .map(|p| p.display().to_string())
}
fn pick_files() -> Option<Vec<String>> {
    rfd::FileDialog::new()
        .pick_files()
        .map(|paths| paths.into_iter().map(|p| p.display().to_string()).collect())
}
fn pick_folder() -> Option<String> {
    rfd::FileDialog::new()
        .pick_folder()
        .map(|p| p.display().to_string())
}
fn pick_save(default_name: &str) -> Option<String> {
    rfd::FileDialog::new()
        .set_file_name(default_name)
        .save_file()
        .map(|p| p.display().to_string())
}
fn pick_save_helium() -> Option<String> {
    pick_save("cifrado.helium")
}
fn pick_save_decrypted() -> Option<String> {
    pick_save("descifrado.bin")
}

impl DtxApp {
    fn log(&mut self, msg: &str) {
        self.log.push_str(msg);
        self.log.push('\n');
    }

    fn file_row(
        ui: &mut egui::Ui,
        label: &str,
        value: &mut String,
        mut pick: impl FnMut() -> Option<String>,
    ) {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.text_edit_singleline(value);
            if ui.button("Examinar...").clicked() {
                if let Some(p) = pick() {
                    *value = p;
                }
            }
        });
    }

    fn do_compress(&mut self) {
        if self.input.is_empty() || self.output.is_empty() {
            self.log("ERROR: elige archivo de entrada y de salida.");
            return;
        }
        let data = match std::fs::read(&self.input) {
            Ok(d) => d,
            Err(e) => {
                self.log(&format!("ERROR leyendo entrada: {}", e));
                return;
            }
        };
        let config = compressor::CompressConfig {
            level: self.level,
            embed_tokenizer: self.embed,
            ..Default::default()
        };

        // Aurora (C) no necesita tokenizador. Si esta marcado, va primero.
        // Auto gana a todo: el elige entre RAW, FAST-S, Deuterium y Aurora.
        if self.use_auto {
            let tok_opt = if self.tokenizer_path.trim().is_empty() {
                None
            } else {
                match trainer::load_tokenizer(Path::new(&self.tokenizer_path)) {
                    Ok(t) => Some(t),
                    Err(e) => {
                        self.log(&format!("ERROR: {}", e));
                        return;
                    }
                }
            };
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {}", e));
                    return;
                }
            };
            match crate::auto::auto_compress(&mut f, &data, tok_opt.as_ref(), &config) {
                Ok(o) => {
                    let ratio =
                        o.outcome.comp_size as f64 / o.outcome.orig_size.max(1) as f64 * 100.0;
                    self.last_info = format!(
                        "Comprimido Auto -> {}: {} -> {} bytes ({:.1}%, {:.2}x)",
                        o.chosen,
                        o.outcome.orig_size,
                        o.outcome.comp_size,
                        ratio,
                        o.outcome.orig_size as f64 / o.outcome.comp_size.max(1) as f64
                    );
                    self.log(&format!("OK {}", self.last_info));
                    for cand in &o.candidates {
                        self.log(&format!(
                            "  Auto {}: est. {:.0} bytes, est. {:.1} ms",
                            cand.name, cand.estimated_full, cand.estimated_time_ms
                        ));
                    }
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con Auto: {}", e)),
            }
            return;
        }
        if self.use_oxygen {
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {e}"));
                    return;
                }
            };
            let bitrate = self.oxygen_bitrate.clamp(32, 256) as u16;
            match compressor::compress_oxygen(&mut f, &data, bitrate) {
                Ok(o) => {
                    self.last_info = format!(
                        "Comprimido Oxygen a Opus ({bitrate} kbit/s, con pérdida): {} -> {} bytes",
                        o.orig_size, o.comp_size
                    );
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con Oxygen: {e}")),
            }
            return;
        }
        if self.use_nitrogen {
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {e}"));
                    return;
                }
            };
            let level = self.nitrogen_level.clamp(3, 13) as u8;
            match compressor::compress_nitrogen(&mut f, &data, level) {
                Ok(o) => {
                    let ratio = o.comp_size as f64 / o.orig_size.max(1) as f64 * 100.0;
                    self.last_info = format!(
                        "Comprimido Nitrogen esfuerzo {level} (audio lossless): {} -> {} bytes ({:.1}%, {:.2}x)",
                        o.orig_size,
                        o.comp_size,
                        ratio,
                        o.orig_size as f64 / o.comp_size.max(1) as f64
                    );
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con Nitrogen: {e}")),
            }
            return;
        }
        if self.use_carbon {
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {e}"));
                    return;
                }
            };
            let level = self.carbon_level.clamp(8, 26) as u8;
            match compressor::compress_carbon(&mut f, &data, level) {
                Ok(o) => {
                    self.last_info = format!(
                        "Comprimido Carbón nivel {level} (vídeo con pérdida, H.264/Matroska): {} -> {} bytes",
                        o.orig_size, o.comp_size
                    );
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con Carbón: {e}")),
            }
            return;
        }
        if self.use_boron {
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {e}"));
                    return;
                }
            };
            let level = self.boron_level.clamp(6, 21) as u8;
            match compressor::compress_boron(&mut f, &data, level) {
                Ok(o) => {
                    self.last_info = format!(
                        "Comprimido Boron nivel {level} (imagen con pérdida, JPEG): {} -> {} bytes",
                        o.orig_size, o.comp_size
                    );
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con Boron: {e}")),
            }
            return;
        }
        if self.use_berilium {
            if let Err(e) = crate::video::validate_video(&data) {
                self.log(&format!("ERROR: {e}"));
                return;
            }
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {}", e));
                    return;
                }
            };
            let level = self.berilium_level.clamp(5, 16) as u8;
            match compressor::compress_berilium(&mut f, &data, level) {
                Ok(o) => {
                    let ratio = o.comp_size as f64 / o.orig_size.max(1) as f64 * 100.0;
                    self.last_info = format!(
                        "Comprimido Berilium esfuerzo {level} (vídeo lossless): {} -> {} bytes ({:.1}%, {:.2}x)",
                        o.orig_size,
                        o.comp_size,
                        ratio,
                        o.orig_size as f64 / o.comp_size.max(1) as f64
                    );
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con Berilium: {e}")),
            }
            return;
        }
        if self.use_lithium {
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {}", e));
                    return;
                }
            };
            match compressor::compress_lithium(&mut f, &data, self.lithium_level.clamp(3, 13) as u8)
            {
                Ok(o) => {
                    let ratio = o.comp_size as f64 / o.orig_size.max(1) as f64 * 100.0;
                    self.last_info = format!(
                        "Comprimido Lithium esfuerzo {} (lossless): {} -> {} bytes ({:.1}%, {:.2}x)",
                        self.lithium_level,
                        o.orig_size,
                        o.comp_size,
                        ratio,
                        o.orig_size as f64 / o.comp_size.max(1) as f64
                    );
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con Lithium: {e}")),
            }
            return;
        }
        if self.use_aurora {
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {}", e));
                    return;
                }
            };
            match compressor::compress_aurora(&mut f, &data) {
                Ok(o) => {
                    let ratio = o.comp_size as f64 / o.orig_size.max(1) as f64 * 100.0;
                    self.last_info = format!(
                        "Comprimido Aurora (C): {} -> {} bytes ({:.1}%, {:.2}x)",
                        o.orig_size,
                        o.comp_size,
                        ratio,
                        o.orig_size as f64 / o.comp_size.max(1) as f64
                    );
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con Aurora: {}", e)),
            }
            return;
        }

        if self.use_deuterium {
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {}", e));
                    return;
                }
            };
            match compressor::compress_deuterium(&mut f, &data) {
                Ok(o) => {
                    let ratio = o.comp_size as f64 / o.orig_size.max(1) as f64 * 100.0;
                    self.last_info = format!(
                        "Comprimido Deuterium (Rust): {} -> {} bytes ({:.1}%, {:.2}x)",
                        o.orig_size,
                        o.comp_size,
                        ratio,
                        o.orig_size as f64 / o.comp_size.max(1) as f64
                    );
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con Deuterium: {}", e)),
            }
            return;
        }

        if self.use_protium || self.use_tritium {
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {}", e));
                    return;
                }
            };
            let (profile, outcome) = if self.use_protium {
                ("Protium", compressor::compress_protium(&mut f, &data))
            } else {
                ("Tritium", compressor::compress_tritium(&mut f, &data))
            };
            match outcome {
                Ok(o) => {
                    let ratio = o.comp_size as f64 / o.orig_size.max(1) as f64 * 100.0;
                    self.last_info = format!(
                        "Comprimido {profile}: {} -> {} bytes ({:.1}%, {:.2}x)",
                        o.orig_size,
                        o.comp_size,
                        ratio,
                        o.orig_size as f64 / o.comp_size.max(1) as f64
                    );
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con {profile}: {e}")),
            }
            return;
        }

        // FAST-S: si esta marcado y hay tokenizer, usa el nivel. Si no hay
        // tokenizer, cae al FAST normal que ya hace RAW, para no romper nada.
        if self.use_fast_speed && !self.tokenizer_path.trim().is_empty() {
            let speed = self.fast_speed.clamp(1, 9) as u8;
            let tok = match trainer::load_tokenizer(Path::new(&self.tokenizer_path)) {
                Ok(t) => t,
                Err(e) => {
                    self.log(&format!("ERROR: {}", e));
                    return;
                }
            };
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {}", e));
                    return;
                }
            };
            match compressor::compress_fast_speed(&mut f, &data, &tok, speed, &config) {
                Ok(o) => {
                    let ratio = o.comp_size as f64 / o.orig_size.max(1) as f64 * 100.0;
                    self.last_info = format!("Comprimido {}: {} -> {} bytes ({:.1}%, {:.2}x) | tokens: {} | embebido: {}", compressor::fast_speed_name(speed), o.orig_size, o.comp_size, ratio, o.orig_size as f64 / o.comp_size.max(1) as f64, o.num_tokens, o.embedded);
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR comprimiendo con FAST-S: {}", e)),
            }
            return;
        }

        let outcome = if self.tokenizer_path.trim().is_empty() {
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {}", e));
                    return;
                }
            };
            compressor::compress_raw(&mut f, &data, &config)
        } else {
            let tok = match trainer::load_tokenizer(Path::new(&self.tokenizer_path)) {
                Ok(t) => t,
                Err(e) => {
                    self.log(&format!("ERROR: {}", e));
                    return;
                }
            };
            let mut f = match std::fs::File::create(&self.output) {
                Ok(f) => f,
                Err(e) => {
                    self.log(&format!("ERROR creando salida: {}", e));
                    return;
                }
            };
            compressor::compress_fast(&mut f, &data, &tok, &config)
        };

        match outcome {
            Ok(o) => {
                let ratio = o.comp_size as f64 / o.orig_size.max(1) as f64 * 100.0;
                self.last_info = format!(
                    "Comprimido FAST: {} -> {} bytes ({:.1}%, {:.2}x) | tokens: {} | RAW: {} | embebido: {}",
                    o.orig_size,
                    o.comp_size,
                    ratio,
                    o.orig_size as f64 / o.comp_size.max(1) as f64,
                    o.num_tokens,
                    o.was_raw,
                    o.embedded
                );
                self.log(&format!("OK {}", self.last_info));
                if o.embedded {
                    self.log("Nota: el .dtx lleva el tokenizador dentro, por eso pesa mas. Desmarca 'Embeber' si quieres el archivo mas pequeno.");
                }
            }
            Err(e) => self.log(&format!("ERROR comprimiendo: {}", e)),
        }
    }

    fn do_decompress(&mut self) {
        if self.input.is_empty() || self.output.is_empty() {
            self.log("ERROR: elige archivo .dtx de entrada y salida.");
            return;
        }
        let mut f = match std::fs::File::open(&self.input) {
            Ok(f) => f,
            Err(e) => {
                self.log(&format!("ERROR abriendo .dtx: {}", e));
                return;
            }
        };
        let external: Option<Tokenizer> = if self.tokenizer_path.trim().is_empty() {
            None
        } else {
            match trainer::load_tokenizer(Path::new(&self.tokenizer_path)) {
                Ok(t) => Some(t),
                Err(e) => {
                    self.log(&format!("ERROR cargando tokenizador externo: {}", e));
                    return;
                }
            }
        };
        match compressor::decompress(&mut f, external.as_ref()) {
            Ok(data) => {
                if let Err(e) = std::fs::write(&self.output, &data) {
                    self.log(&format!("ERROR escribiendo salida: {}", e));
                } else {
                    self.last_info =
                        format!("Descomprimido: {} bytes -> {}", data.len(), self.output);
                    self.log(&format!("OK {}", self.last_info));
                }
            }
            Err(e) => self.log(&format!("ERROR descomprimiendo: {}", e)),
        }
    }

    fn do_helium(&mut self) {
        if self.helium_input.trim().is_empty()
            || self.helium_output.trim().is_empty()
            || self.helium_key_path.trim().is_empty()
        {
            self.log("ERROR: selecciona archivo de entrada, salida y llave Helium.");
            return;
        }
        let input = Path::new(&self.helium_input);
        let key_path = Path::new(&self.helium_key_path);
        let output = Path::new(&self.helium_output);
        if let Err(e) = crate::helium::ensure_safe_output(input, key_path, output) {
            self.log(&format!("ERROR: {e}"));
            return;
        }
        let secret = match crate::helium::load_key(key_path) {
            Ok(key) => key,
            Err(e) => {
                self.log(&format!("ERROR cargando llave Helium: {e}"));
                return;
            }
        };
        let input_bytes = match std::fs::read(input) {
            Ok(data) => data,
            Err(e) => {
                self.log(&format!("ERROR leyendo entrada: {e}"));
                return;
            }
        };
        let result = if self.helium_decrypt {
            crate::helium::decrypt(&input_bytes, &secret)
        } else {
            crate::helium::encrypt(&input_bytes, &secret, self.helium_level as u8)
        };
        match result {
            Ok(data) => match std::fs::write(output, &data) {
                Ok(()) => {
                    self.last_info = if self.helium_decrypt {
                        format!(
                            "Helium autenticado y descifrado: {} bytes -> {}",
                            data.len(),
                            output.display()
                        )
                    } else {
                        format!(
                            "Helium cifrado (nivel {}, sin compresión): {} -> {} bytes",
                            self.helium_level,
                            input_bytes.len(),
                            data.len()
                        )
                    };
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR escribiendo salida: {e}")),
            },
            Err(e) => self.log(&format!("ERROR Helium: {e}")),
        }
    }

    fn do_archive(&mut self) {
        if self.archive_input.trim().is_empty() || self.archive_output.trim().is_empty() {
            self.log("ERROR: elige la entrada y el destino.");
            return;
        }
        if self.archive_extract {
            match archive::unpack(
                Path::new(&self.archive_input),
                Path::new(&self.archive_output),
            ) {
                Ok((written, count, algorithm)) => self.log(&format!(
                    "OK: extraídos {count} archivos ({written} bytes) con {} en {}",
                    algorithm.label(),
                    self.archive_output
                )),
                Err(e) => self.log(&format!("ERROR extrayendo archivo: {e}")),
            }
        } else {
            let inputs = [PathBuf::from(&self.archive_input)];
            match archive::pack(
                &inputs,
                Path::new(&self.archive_output),
                self.archive_algorithm,
            ) {
                Ok((original, packed, count)) => self.log(&format!(
                    "OK: empaquetados {count} archivos con {}: {original} -> {packed} bytes",
                    self.archive_algorithm.label()
                )),
                Err(e) => self.log(&format!("ERROR empaquetando archivo: {e}")),
            }
        }
    }

    fn do_convert(&mut self) {
        let resize = self
            .convert_resize
            .then_some((self.convert_max_width, self.convert_max_height));
        if self.convert_batch {
            self.do_convert_batch(resize);
            return;
        }
        if self.convert_input.trim().is_empty() || self.convert_output.trim().is_empty() {
            self.log("ERROR: elige la imagen de entrada y la ruta de salida.");
            return;
        }
        match crate::images::convert_image_with_resize(
            Path::new(&self.convert_input),
            Path::new(&self.convert_output),
            self.convert_format,
            self.jpeg_quality,
            resize,
        ) {
            Ok(()) => {
                self.last_info = format!(
                    "Conversión a {} completada: {}",
                    self.convert_format.label(),
                    self.convert_output
                );
                self.log(&format!("OK {}", self.last_info));
            }
            Err(e) => self.log(&format!("ERROR convirtiendo imagen: {e}")),
        }
    }

    fn do_convert_batch(&mut self, resize: Option<(u32, u32)>) {
        if self.convert_files.is_empty() {
            self.log("ERROR: añade al menos una imagen para la conversión por lotes.");
            return;
        }
        if self.convert_folder.trim().is_empty() {
            self.log("ERROR: elige la carpeta de destino para la conversión por lotes.");
            return;
        }

        let folder = PathBuf::from(&self.convert_folder);
        if let Err(e) = std::fs::create_dir_all(&folder) {
            self.log(&format!("ERROR creando la carpeta de destino: {e}"));
            return;
        }

        let mut converted = 0usize;
        let mut failed = 0usize;
        for source in self.convert_files.clone() {
            let input = Path::new(&source);
            let stem = input
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("imagen");
            let base_name = format!("{stem}_convertida.{}", self.convert_format.extension());
            let mut output = folder.join(&base_name);
            let mut suffix = 2usize;
            while output.exists() {
                output = folder.join(format!(
                    "{stem}_convertida_{suffix}.{}",
                    self.convert_format.extension()
                ));
                suffix += 1;
            }

            match crate::images::convert_image_with_resize(
                input,
                &output,
                self.convert_format,
                self.jpeg_quality,
                resize,
            ) {
                Ok(()) => {
                    converted += 1;
                    self.log(&format!("OK {} -> {}", input.display(), output.display()));
                }
                Err(e) => {
                    failed += 1;
                    let _ = std::fs::remove_file(&output);
                    self.log(&format!("ERROR convirtiendo {}: {e}", input.display()));
                }
            }
        }

        self.last_info = format!(
            "Conversión por lotes terminada: {converted} correctas, {failed} con error u omitidas"
        );
        self.log(&self.last_info.clone());
    }

    fn do_train(&mut self) {
        if self.corpus.is_empty() || self.tokenizer_path.is_empty() {
            self.log("ERROR: elige carpeta de corpus (.txt) y donde guardar tokenizer.json.");
            return;
        }
        let vocab: u32 = self.vocab_size.trim().parse().unwrap_or(8000);
        let config = trainer::TrainerConfig {
            vocab_size: vocab,
            min_frequency: 2,
        };
        match trainer::train_bpe(Path::new(&self.corpus), &config) {
            Ok(tok) => match trainer::save_tokenizer(&tok, Path::new(&self.tokenizer_path)) {
                Ok(()) => {
                    self.last_info = format!(
                        "Tokenizador entrenado: {} tokens -> {}",
                        tok.get_vocab_size(true),
                        self.tokenizer_path
                    );
                    self.log(&format!("OK {}", self.last_info));
                }
                Err(e) => self.log(&format!("ERROR guardando: {}", e)),
            },
            Err(e) => self.log(&format!("ERROR entrenando: {}", e)),
        }
    }

    fn do_test(&mut self) {
        if self.tokenizer_path.trim().is_empty() {
            self.test_info = "Elige un tokenizer.json para probar.".to_string();
            return;
        }
        let tok = match trainer::load_tokenizer(Path::new(&self.tokenizer_path)) {
            Ok(t) => t,
            Err(e) => {
                self.test_info = format!("ERROR: {}", e);
                return;
            }
        };
        let enc = match tok.encode(self.test_text.as_str(), false) {
            Ok(e) => e,
            Err(e) => {
                self.test_info = format!("ERROR encode: {}", e);
                return;
            }
        };
        let ids = enc.get_ids().to_vec();
        match tok.decode(&ids, true) {
            Ok(back) => {
                let ok = back == self.test_text;
                self.test_info = format!(
                    "Tokens: {} | Ida y vuelta {} \nOriginal: {:?}\nDecodificado: {:?}",
                    ids.len(),
                    if ok {
                        "OK (igual)"
                    } else {
                        "FALLO (distinto, aqui estaba el bug del decoder)"
                    },
                    self.test_text,
                    back
                );
            }
            Err(e) => self.test_info = format!("ERROR decode: {}", e),
        }
    }

    fn do_benchmark(&mut self) {
        let data: Vec<u8> = if self.bench_input.trim().is_empty() {
            self.test_text.repeat(8000).into_bytes()
        } else {
            match std::fs::read(&self.bench_input) {
                Ok(d) => d,
                Err(e) => {
                    self.log(&format!("ERROR leyendo archivo benchmark: {}", e));
                    return;
                }
            }
        };
        if data.is_empty() {
            self.log("ERROR: archivo de benchmark vacio.");
            return;
        }
        let owned: Option<Tokenizer> = if self.tokenizer_path.trim().is_empty() {
            None
        } else {
            match trainer::load_tokenizer(Path::new(&self.tokenizer_path)) {
                Ok(t) => Some(t),
                Err(e) => {
                    self.log(&format!("ERROR cargando tokenizer: {}", e));
                    return;
                }
            }
        };
        let rows = compressor::run_benchmark(&data, owned.as_ref());
        let mut out = format!(
            "Benchmark sobre {} bytes ({:.2} MB)\n",
            data.len(),
            data.len() as f64 / 1_000_000.0
        );
        out.push_str("Config | Salida | Ratio | Comp ms | Decomp ms | MB/s | OK\n");
        for r in &rows {
            out.push_str(&format!(
                "{:<38} | {:>7} | {:>5.1}% | {:>7.1} | {:>9.1} | {:>5.1} | {}\n",
                r.name,
                r.comp_size,
                r.ratio_pct,
                r.comp_ms,
                r.decomp_ms,
                r.total_mb_s,
                if r.ok { "SI" } else { "NO" }
            ));
        }
        if let Some(best) = rows.iter().filter(|r| r.ok).max_by(|x, y| {
            x.total_mb_s
                .partial_cmp(&y.total_mb_s)
                .unwrap_or(std::cmp::Ordering::Equal)
        }) {
            out.push_str(&format!(
                "\nMas rapido: {} ({:.1} MB/s)\n",
                best.name, best.total_mb_s
            ));
        }
        if let Some(best) = rows
            .iter()
            .filter(|r| r.ok)
            .min_by(|x, y| x.comp_size.cmp(&y.comp_size))
        {
            out.push_str(&format!(
                "Mejor ratio: {} ({} bytes, {:.1}%)\n",
                best.name, best.comp_size, best.ratio_pct
            ));
        }
        if owned.is_none() {
            out.push_str("\nSin tokenizer solo se miden RAW + Aurora. Pon un tokenizer para ver BPE y FAST.\n");
        }
        out.push_str("\nAurora solo se mide si el archivo es <=200KB, porque es muy lento.\n");
        self.bench_result = out.clone();
        self.last_info = format!(
            "Benchmark listo: {} bytes, {} configs",
            data.len(),
            rows.len()
        );
        self.log(&out);
    }
}

impl eframe::App for DtxApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("DTX v2 - Compresor con BPE");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("egui + eframe");
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Compress, "Comprimir");
                ui.selectable_value(&mut self.tab, Tab::Decompress, "Descomprimir");
                ui.selectable_value(&mut self.tab, Tab::Helium, "Helium");
                ui.selectable_value(&mut self.tab, Tab::Archive, "Varios archivos");
                ui.selectable_value(&mut self.tab, Tab::Convert, "Conversión");
                ui.selectable_value(&mut self.tab, Tab::Train, "Entrenar");
                ui.selectable_value(&mut self.tab, Tab::Test, "Probar ida y vuelta");
                ui.selectable_value(&mut self.tab, Tab::Benchmark, "Benchmark");
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                match self.tab {
                    Tab::Compress => {
                        ui.heading("Comprimir");
                        ui.label("Elige un archivo y un perfil. El tokenizador solo se usa en los modos FAST/BPE.");
                        ui.add_space(8.0);
                        Self::file_row(ui, "Entrada:", &mut self.input, pick_file);
                        Self::file_row(ui, "Salida .dtx:", &mut self.output, || pick_save("salida.dtx"));
                        Self::file_row(ui, "Tokenizer:", &mut self.tokenizer_path, pick_file);
                        ui.label("Si dejas Tokenizer vacío en modo FAST, comprime en modo RAW (zstd directo, sin BPE).");
                        ui.add_space(8.0);
                        ui.add(egui::Slider::new(&mut self.level, 1..=22).text("Nivel zstd"));
                        ui.checkbox(
                            &mut self.embed,
                            "Embeber tokenizador en el .dtx (autocontenido, pero mas grande)",
                        );
                        ui.checkbox(
                            &mut self.use_auto,
                            "Usar Auto (prueba en muestra y elige el mejor)",
                        );
                        ui.label("Auto tiene prioridad: evalúa los métodos automáticamente y mantiene su flujo de selección.");
                        ui.checkbox(
                            &mut self.use_lithium,
                            "Usar Lithium para imagen (lossless, conserva los bytes originales)",
                        );
                        ui.add(egui::Slider::new(&mut self.lithium_level, 3..=13).text("Esfuerzo Lithium (3–13)"));
                        ui.label("El nivel prueba zstd 3 hasta el nivel elegido y conserva el archivo comprimido más pequeño; los niveles altos tardan más. Lithium acepta PNG, JPEG, WebP, BMP, GIF y TIFF, y restaura exactamente los bytes originales.");
                        ui.checkbox(
                            &mut self.use_berilium,
                            "Usar Berilium para vídeo (lossless, conserva los bytes originales)",
                        );
                        ui.add(egui::Slider::new(&mut self.berilium_level, 5..=16).text("Esfuerzo Berilium (5–16)"));
                        ui.label("Berilium acepta contenedores MP4/MOV/3GP, MKV/WebM, AVI, FLV, MPEG-TS/PS y Ogg Theora. No recodifica: al descomprimir recupera exactamente el archivo original. Prueba zstd desde 5 hasta el nivel elegido y guarda el resultado más pequeño; los vídeos ya comprimidos pueden reducirse poco.");
                        ui.checkbox(
                            &mut self.use_boron,
                            "Usar Boron para imagen (con pérdida, JPEG)",
                        );
                        ui.add(egui::Slider::new(&mut self.boron_level, 6..=21).text("Nivel Boron (6–21)"));
                        ui.label("Boron recodifica como JPEG: 6 conserva más detalle; 21 aplica mucha más pérdida. Las transparencias se componen sobre blanco y GIF usa su primer fotograma. Al descomprimir se obtiene un JPEG, no los bytes originales.");
                        ui.checkbox(
                            &mut self.use_carbon,
                            "Usar Carbón para vídeo (con pérdida, H.264)",
                        );
                        ui.add(egui::Slider::new(&mut self.carbon_level, 8..=26).text("Nivel Carbón / CRF (8–26)"));
                        ui.label("Carbón usa FFmpeg para codificar H.264 en Matroska; 8 conserva más calidad y 26 pierde mucho más. El audio se copia sin recodificar. Al descomprimir se obtiene un vídeo MKV recodificado, no el original; requiere FFmpeg instalado.");
                        ui.checkbox(
                            &mut self.use_nitrogen,
                            "Usar Nitrogen para audio (lossless, conserva los bytes originales)",
                        );
                        ui.add(egui::Slider::new(&mut self.nitrogen_level, 3..=13).text("Esfuerzo Nitrogen (3–13)"));
                        ui.label("Nitrogen conserva exactamente el archivo de audio. Prueba zstd desde el nivel 3 hasta el elegido y guarda el resultado más pequeño; los formatos de audio ya comprimidos pueden reducirse poco.");
                        ui.checkbox(
                            &mut self.use_oxygen,
                            "Usar Oxygen para audio (con pérdida, Opus)",
                        );
                        ui.add(egui::Slider::new(&mut self.oxygen_bitrate, 32..=256).text("Bitrate Oxygen (kbit/s)"));
                        ui.label("Oxygen recodifica el primer flujo de audio como Opus/Ogg mediante FFmpeg. Un bitrate alto conserva más calidad; al descomprimir se obtiene audio Opus, no los bytes originales.");
                        ui.checkbox(
                            &mut self.use_aurora,
                            "Usar Aurora (C, context-mixing, MUY lento pero MUY compresivo, sin tokenizador)",
                        );
                        ui.label("Si marcas Aurora, ignora Tokenizer y Nivel. Para archivos grandes, prueba primero con uno pequeno.");
                        ui.checkbox(
                            &mut self.use_deuterium,
                            "Usar Deuterium (Rust, BWT+MTF+RLE+Range1, sin tokenizador)",
                        );
                        ui.label("Aurora tiene prioridad sobre Deuterium; ambos ignoran Tokenizer y Nivel.");
                        ui.checkbox(&mut self.use_protium, "Usar Protium (zstd 22, prioriza compresión)");
                        ui.checkbox(&mut self.use_tritium, "Usar Tritium (zstd 1, prioriza velocidad)");
                        ui.label("Prioridad manual: Oxygen > Nitrogen > Carbón > Boron > Berilium > Lithium > Aurora > Deuterium > Protium > Tritium > FAST-S (Auto tiene prioridad sobre todas).");
                        ui.checkbox(
                            &mut self.use_fast_speed,
                            "Usar FAST-S (FAST con nivel de velocidad 1-9)",
                        );
                        ui.add(egui::Slider::new(&mut self.fast_speed, 1..=9).text("Nivel FAST-S"));
                        ui.label("1 = ultra-rapido, sin embeber. 3 = FAST normal. 9 = maximo, zstd 22.");
                        ui.add_space(8.0);
                        if ui.button("Comprimir").clicked() {
                            self.do_compress();
                        }
                    }
                    Tab::Decompress => {
                        ui.heading("Descomprimir");
                        ui.label("Si el .dtx lleva el tokenizador embebido, no hace falta poner nada en Tokenizer.");
                        ui.add_space(8.0);
                        Self::file_row(ui, "Entrada .dtx:", &mut self.input, pick_file);
                        Self::file_row(ui, "Salida:", &mut self.output, || pick_save("salida.txt"));
                        Self::file_row(
                            ui,
                            "Tokenizer (solo si el .dtx NO lo lleva):",
                            &mut self.tokenizer_path,
                            pick_file,
                        );
                        ui.add_space(8.0);
                        if ui.button("Descomprimir").clicked() {
                            self.do_decompress();
                        }
                    }
                    Tab::Helium => {
                        ui.heading("Helium — cifrado autenticado");
                        ui.label("Helium cifra archivos; no los comprime. Usa una llave aleatoria de 256 bits.");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.helium_decrypt, false, "Cifrar");
                            ui.radio_value(&mut self.helium_decrypt, true, "Descifrar");
                        });
                        Self::file_row(
                            ui,
                            if self.helium_decrypt { "Entrada .helium:" } else { "Archivo de entrada:" },
                            &mut self.helium_input,
                            pick_file,
                        );
                        let output_picker: fn() -> Option<String> = if self.helium_decrypt {
                            pick_save_decrypted
                        } else {
                            pick_save_helium
                        };
                        Self::file_row(
                            ui,
                            "Guardar como:",
                            &mut self.helium_output,
                            output_picker,
                        );
                        Self::file_row(
                            ui,
                            "Llave Helium:",
                            &mut self.helium_key_path,
                            pick_file,
                        );
                        if ui.button("Generar llave aleatoria…").clicked() {
                            if let Some(path) = pick_save("helium.key") {
                                match crate::helium::generate_key(Path::new(&path)) {
                                    Ok(()) => {
                                        self.helium_key_path = path.clone();
                                        self.log(&format!("Llave Helium creada en {path}"));
                                    }
                                    Err(e) => self.log(&format!("ERROR generando llave: {e}")),
                                }
                            }
                        }
                        if !self.helium_decrypt {
                            ui.add(egui::Slider::new(&mut self.helium_level, 3..=10).text("Nivel Helium"));
                            ui.label("El nivel ajusta memoria y pasadas de Argon2id; el cifrado autenticado XChaCha20-Poly1305 siempre usa 256 bits. Nivel alto tarda más.");
                        }
                        ui.add_space(8.0);
                        if ui.button(if self.helium_decrypt { "Descifrar y verificar" } else { "Cifrar con Helium" }).clicked() {
                            self.do_helium();
                        }
                    }
                    Tab::Archive => {
                        ui.heading("Empaquetado multiarchivo DTXA");
                        ui.checkbox(&mut self.archive_extract, "Extraer un contenedor DTXA");
                        ui.add_space(8.0);
                        if self.archive_extract {
                            Self::file_row(ui, "Archivo DTXA:", &mut self.archive_input, pick_file);
                            Self::file_row(ui, "Carpeta de destino:", &mut self.archive_output, pick_folder);
                        } else {
                            ui.horizontal(|ui| {
                                ui.label("Entrada (archivo o carpeta):");
                                ui.text_edit_singleline(&mut self.archive_input);
                                if ui.button("Elegir archivo...").clicked() {
                                    if let Some(path) = pick_file() {
                                        self.archive_input = path;
                                    }
                                }
                                if ui.button("Elegir carpeta...").clicked() {
                                    if let Some(path) = pick_folder() {
                                        self.archive_input = path;
                                    }
                                }
                            });
                            Self::file_row(ui, "Guardar como:", &mut self.archive_output, || pick_save("archivo.dtxa"));
                            ui.label("Las carpetas conservan sus rutas relativas; el extractor rechaza rutas inseguras.");
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut self.archive_algorithm, archive::Algorithm::Tritium, "Tritium — rápido");
                                ui.radio_value(&mut self.archive_algorithm, archive::Algorithm::Deuterium, "Deuterium");
                                ui.radio_value(&mut self.archive_algorithm, archive::Algorithm::Protium, "Protium — compacto");
                            });
                        }
                        if ui.button(if self.archive_extract { "Extraer" } else { "Empaquetar" }).clicked() {
                            self.do_archive();
                        }
                    }
                    Tab::Convert => {
                        ui.heading("Conversión de imágenes");
                        ui.label("Convierte entre PNG, JPEG, WebP, BMP y TIFF. WebP se codifica sin pérdida; JPEG es con pérdida.");
                        ui.add_space(8.0);
                        ui.checkbox(&mut self.convert_batch, "Procesar varias imágenes");
                        if self.convert_batch {
                            ui.horizontal(|ui| {
                                ui.label("Imágenes:");
                                if ui.button("Añadir imágenes…").clicked() {
                                    if let Some(paths) = pick_files() {
                                        for path in paths {
                                            if !self.convert_files.contains(&path) {
                                                self.convert_files.push(path);
                                            }
                                        }
                                    }
                                }
                                if ui.button("Limpiar selección").clicked() {
                                    self.convert_files.clear();
                                }
                            });
                            ui.label(format!("{} imagen(es) seleccionada(s)", self.convert_files.len()));
                            egui::ScrollArea::vertical()
                                .max_height(90.0)
                                .show(ui, |ui| {
                                    for path in &self.convert_files {
                                        ui.label(path);
                                    }
                                });
                            ui.horizontal(|ui| {
                                ui.label("Carpeta de destino:");
                                ui.text_edit_singleline(&mut self.convert_folder);
                                if ui.button("Examinar…").clicked() {
                                    if let Some(path) = pick_folder() {
                                        self.convert_folder = path;
                                    }
                                }
                            });
                        } else {
                            Self::file_row(ui, "Imagen de entrada:", &mut self.convert_input, pick_file);
                        }
                        egui::ComboBox::from_label("Formato de salida")
                            .selected_text(self.convert_format.label())
                            .show_ui(ui, |ui| {
                                for target in [
                                    crate::images::TargetFormat::Png,
                                    crate::images::TargetFormat::Jpeg,
                                    crate::images::TargetFormat::Webp,
                                    crate::images::TargetFormat::Bmp,
                                    crate::images::TargetFormat::Tiff,
                                ] {
                                    ui.selectable_value(
                                        &mut self.convert_format,
                                        target,
                                        target.label(),
                                    );
                                }
                            });
                        ui.label("La conversión de GIF animado usa el primer fotograma.");
                        ui.checkbox(&mut self.convert_resize, "Redimensionar al convertir");
                        if self.convert_resize {
                            ui.horizontal(|ui| {
                                ui.label("Ancho máximo:");
                                ui.add(egui::Slider::new(&mut self.convert_max_width, 1..=16384).suffix(" px"));
                                ui.label("Alto máximo:");
                                ui.add(egui::Slider::new(&mut self.convert_max_height, 1..=16384).suffix(" px"));
                            });
                            ui.label("Mantiene la proporción y no amplía imágenes más pequeñas.");
                        }
                        if self.convert_format == crate::images::TargetFormat::Jpeg {
                            ui.add(egui::Slider::new(&mut self.jpeg_quality, 1..=100).text("Calidad JPEG"));
                            ui.label("La transparencia se compone sobre blanco.");
                        }
                        if !self.convert_batch {
                            let default_name = format!("convertida.{}", self.convert_format.extension());
                            Self::file_row(ui, "Guardar como:", &mut self.convert_output, || pick_save(&default_name));
                        }
                        ui.add_space(8.0);
                        if ui.button(if self.convert_batch { "Convertir imágenes" } else { "Convertir imagen" }).clicked() {
                            self.do_convert();
                        }
                    }
                    Tab::Train => {
                        ui.heading("Entrenar tokenizador BPE");
                        ui.label("Carpeta con archivos .txt. Para probar, con 2-3 archivos pequenos y vocab 8000 sobra.");
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label("Corpus:");
                            ui.text_edit_singleline(&mut self.corpus);
                            if ui.button("Examinar...").clicked() {
                                if let Some(p) = pick_folder() {
                                    self.corpus = p;
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Guardar tokenizer.json en:");
                            ui.text_edit_singleline(&mut self.tokenizer_path);
                            if ui.button("Examinar...").clicked() {
                                if let Some(p) = pick_save("tokenizer.json") {
                                    self.tokenizer_path = p;
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Vocab:");
                            ui.text_edit_singleline(&mut self.vocab_size);
                            ui.label("(8000 para pruebas, 32000-100000 para corpus grande)");
                        });
                        ui.add_space(8.0);
                        if ui.button("Entrenar").clicked() {
                            self.do_train();
                        }
                    }
                    Tab::Test => {
                        ui.heading("Probar ida y vuelta");
                        ui.label("Aqui se veia el bug: sin decoder, el texto decodificado salia con caracteres raros y el CRC fallaba.");
                        ui.add_space(8.0);
                        Self::file_row(ui, "Tokenizer:", &mut self.tokenizer_path, pick_file);
                        ui.label("Texto de prueba:");
                        ui.add(
                            egui::TextEdit::multiline(&mut self.test_text)
                                .desired_rows(4)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(8.0);
                        if ui.button("Probar encode -> decode").clicked() {
                            self.do_test();
                        }
                        ui.add_space(8.0);
                        ui.label(&self.test_info);
                    }
                    Tab::Benchmark => {
                        ui.heading("Benchmark de compresión");
                        ui.label("Mide configs sobre los mismos datos y verifica ida y vuelta byte a byte.");
                        ui.label("Sin archivo, usa texto sintetico (tu texto de prueba x8000). Sin tokenizer, solo mide RAW + Aurora.");
                        ui.add_space(8.0);
                        Self::file_row(ui, "Archivo a medir (opcional):", &mut self.bench_input, pick_file);
                        Self::file_row(ui, "Tokenizer:", &mut self.tokenizer_path, pick_file);
                        ui.add_space(8.0);
                        if ui.button("Ejecutar benchmark").clicked() { self.do_benchmark(); }
                        ui.add_space(8.0);
                        ui.label("Berilium se añade para contenedores de vídeo y verifica restauración byte a byte. Lithium se añade para imágenes reconocidas.");
                        ui.label("FAST = ids en u8/u16 + zstd lvl 3. Aurora se limita a archivos <=200KB en benchmark. Deuterium = Rust, BWT+MTF+RLE+Range1.");
                        ui.add(egui::TextEdit::multiline(&mut self.bench_result).desired_rows(14).desired_width(f32::INFINITY));
                    }
                }

                ui.add_space(12.0);
                ui.separator();
                if !self.last_info.is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(120, 200, 120), &self.last_info);
                }
                ui.label("Registro:");
                ui.add(
                    egui::TextEdit::multiline(&mut self.log)
                        .desired_rows(8)
                        .desired_width(f32::INFINITY),
                );
            });
        });
    }
}

pub fn run_gui() -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([780.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "DTX - Compresor con BPE",
        options,
        Box::new(|_cc| Ok(Box::new(DtxApp::default()))),
    )
    .map_err(|e| anyhow!("Error abriendo GUI: {}", e))?;
    Ok(())
}

#[allow(dead_code)]
fn _unused(_p: PathBuf) {}
