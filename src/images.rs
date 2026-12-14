use anyhow::{anyhow, bail, Context, Result};
use image::{
    codecs::jpeg::JpegEncoder, codecs::webp::WebPEncoder, DynamicImage, ImageEncoder, ImageFormat,
};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum TargetFormat {
    Png,
    Jpeg,
    Webp,
    Bmp,
    Tiff,
}

impl TargetFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Webp => "WebP sin pérdida",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
        }
    }

    fn image_format(self) -> ImageFormat {
        match self {
            Self::Png => ImageFormat::Png,
            Self::Jpeg => ImageFormat::Jpeg,
            Self::Webp => ImageFormat::WebP,
            Self::Bmp => ImageFormat::Bmp,
            Self::Tiff => ImageFormat::Tiff,
        }
    }
}

/// Comprueba que el contenido corresponde a una imagen raster reconocida.
pub fn validate_image(data: &[u8]) -> Result<()> {
    image::load_from_memory(data).map(|_| ()).map_err(|e| {
        anyhow!("Lithium requiere una imagen PNG, JPEG, WebP, BMP, GIF o TIFF válida: {e}")
    })
}

/// Recodifica una imagen raster como JPEG con pérdida. Las transparencias se
/// componen sobre blanco; las imágenes animadas usan el primer fotograma.
pub fn encode_lossy_jpeg(data: &[u8], quality: u8) -> Result<Vec<u8>> {
    if !(1..=100).contains(&quality) {
        bail!("La calidad JPEG debe estar entre 1 y 100");
    }
    let image = image::load_from_memory(data)
        .map_err(|e| anyhow!("Boron requiere una imagen raster válida: {e}"))?;
    let rgb = composite_on_white(&image);
    let mut encoded = Vec::new();
    JpegEncoder::new_with_quality(&mut encoded, quality).write_image(
        &rgb,
        image.width(),
        image.height(),
        image::ExtendedColorType::Rgb8,
    )?;
    Ok(encoded)
}

/// Convierte una imagen sin modificar sus dimensiones.
pub fn convert_image(
    input: &Path,
    output: &Path,
    target: TargetFormat,
    jpeg_quality: u8,
) -> Result<()> {
    convert_image_with_resize(input, output, target, jpeg_quality, None)
}

/// Convierte una imagen y, si se indican límites, la ajusta dentro de ellos
/// conservando la proporción y sin ampliar imágenes que ya sean más pequeñas.
pub fn convert_image_with_resize(
    input: &Path,
    output: &Path,
    target: TargetFormat,
    jpeg_quality: u8,
    max_dimensions: Option<(u32, u32)>,
) -> Result<()> {
    let image = image::open(input)
        .with_context(|| format!("No se pudo leer la imagen {}", input.display()))?;
    let image = match max_dimensions {
        Some((max_width, max_height)) => resize_to_fit(image, max_width, max_height)?,
        None => image,
    };

    match target {
        TargetFormat::Jpeg => {
            if !(1..=100).contains(&jpeg_quality) {
                bail!("La calidad JPEG debe estar entre 1 y 100");
            }
            let rgb = composite_on_white(&image);
            let file = std::fs::File::create(output)
                .with_context(|| format!("No se pudo crear {}", output.display()))?;
            JpegEncoder::new_with_quality(file, jpeg_quality).write_image(
                &rgb,
                image.width(),
                image.height(),
                image::ExtendedColorType::Rgb8,
            )?;
        }
        TargetFormat::Webp => {
            let rgba = image.to_rgba8();
            let file = std::fs::File::create(output)
                .with_context(|| format!("No se pudo crear {}", output.display()))?;
            WebPEncoder::new_lossless(file).write_image(
                rgba.as_raw(),
                rgba.width(),
                rgba.height(),
                image::ExtendedColorType::Rgba8,
            )?;
        }
        _ => image
            .save_with_format(output, target.image_format())
            .with_context(|| format!("No se pudo guardar la conversión en {}", output.display()))?,
    }
    Ok(())
}

fn resize_to_fit(image: DynamicImage, max_width: u32, max_height: u32) -> Result<DynamicImage> {
    if max_width == 0 || max_height == 0 {
        bail!("El ancho y el alto máximos deben ser mayores que cero");
    }

    let (width, height) = (image.width(), image.height());
    let scale = (max_width as f64 / width as f64)
        .min(max_height as f64 / height as f64)
        .min(1.0);
    let new_width = ((width as f64 * scale).round() as u32).max(1);
    let new_height = ((height as f64 * scale).round() as u32).max(1);

    if new_width == width && new_height == height {
        Ok(image)
    } else {
        Ok(image.resize_exact(new_width, new_height, image::imageops::FilterType::Lanczos3))
    }
}

fn composite_on_white(image: &DynamicImage) -> Vec<u8> {
    let rgba = image.to_rgba8();
    let mut rgb = Vec::with_capacity(rgba.width() as usize * rgba.height() as usize * 3);
    for pixel in rgba.pixels() {
        let alpha = pixel[3] as u16;
        for channel in 0..3 {
            let value = (pixel[channel] as u16 * alpha + 255 * (255 - alpha) + 127) / 255;
            rgb.push(value as u8);
        }
    }
    rgb
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;
    use std::io::Cursor;

    fn test_root(label: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "dtx-image-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn lithium_image_validation_accepts_and_rejects_expected_data() {
        let image = DynamicImage::new_rgb8(2, 2);
        let mut encoded = Cursor::new(Vec::new());
        image.write_to(&mut encoded, ImageFormat::Png).unwrap();
        validate_image(encoded.get_ref()).unwrap();
        assert!(validate_image(b"not an image").is_err());
    }

    #[test]
    fn converts_to_each_supported_format() {
        let root = test_root("convert");
        let input = root.join("input.png");
        let source = image::RgbaImage::from_fn(8, 6, |x, y| {
            image::Rgba([x as u8 * 20, y as u8 * 30, 120, (x * 31) as u8])
        });
        DynamicImage::ImageRgba8(source.clone())
            .save(&input)
            .unwrap();

        for target in [
            TargetFormat::Png,
            TargetFormat::Jpeg,
            TargetFormat::Webp,
            TargetFormat::Bmp,
            TargetFormat::Tiff,
        ] {
            let output = root.join(format!("output.{}", target.extension()));
            convert_image(&input, &output, target, 90).unwrap();
            let converted = image::open(&output).unwrap();
            assert_eq!(converted.dimensions(), (8, 6), "formato {}", target.label());
            if target == TargetFormat::Webp {
                assert_eq!(converted.to_rgba8(), source);
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn resize_keeps_aspect_ratio_and_respects_maximum_dimensions() {
        let root = test_root("resize");
        let input = root.join("large.png");
        let output = root.join("resized.png");
        DynamicImage::new_rgb8(100, 50).save(&input).unwrap();

        convert_image_with_resize(&input, &output, TargetFormat::Png, 90, Some((40, 40))).unwrap();

        assert_eq!(image::open(&output).unwrap().dimensions(), (40, 20));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn resize_does_not_upscale_small_images() {
        let root = test_root("no-upscale");
        let input = root.join("small.png");
        let output = root.join("unchanged.png");
        DynamicImage::new_rgb8(12, 8).save(&input).unwrap();

        convert_image_with_resize(&input, &output, TargetFormat::Png, 90, Some((100, 100)))
            .unwrap();

        assert_eq!(image::open(&output).unwrap().dimensions(), (12, 8));
        std::fs::remove_dir_all(root).unwrap();
    }
}
