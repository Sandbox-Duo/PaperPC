//! Leitor PNG estático em puro Rust para imagens extraídas de pacotes por
//! ferramentas externas. Não suporta animação nem vídeo.

use std::io::Cursor;

use png::{ColorType, Transformations};

use crate::image::RgbaImage;

const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// Decodifica um PNG (8 bits por canal, após expansão de paleta/tRNS) em RGBA8.
pub fn decode_png(bytes: &[u8]) -> Result<RgbaImage, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(
        Transformations::EXPAND | Transformations::ALPHA | Transformations::STRIP_16,
    );
    let mut reader = decoder
        .read_info()
        .map_err(|error| format!("PNG inválido: {error}"))?;
    let (width, height) = {
        let info = reader.info();
        (info.width, info.height)
    };
    if width == 0 || height == 0 {
        return Err("dimensões do PNG inválidas".to_owned());
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| "imagem demasiado grande".to_owned())?;
    if pixels > MAX_PIXELS {
        return Err("imagem demasiado grande".to_owned());
    }
    let mut buffer = vec![
        0u8;
        reader
            .output_buffer_size()
            .ok_or_else(|| "PNG demasiado grande".to_owned())?
    ];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| format!("PNG inválido: {error}"))?;
    let data = &buffer[..info.buffer_size()];
    let expected_pixels = width as usize * height as usize;
    let mut rgba = Vec::with_capacity(expected_pixels * 4);
    match info.color_type {
        ColorType::Rgba => {
            if data.len() != expected_pixels * 4 {
                return Err("dados RGBA do PNG inválidos".to_owned());
            }
            rgba.extend_from_slice(data);
        }
        ColorType::Rgb => {
            if data.len() != expected_pixels * 3 {
                return Err("dados RGB do PNG inválidos".to_owned());
            }
            for pixel in data.chunks_exact(3) {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
        }
        ColorType::GrayscaleAlpha => {
            if data.len() != expected_pixels * 2 {
                return Err("dados em tons de cinza do PNG inválidos".to_owned());
            }
            for pixel in data.chunks_exact(2) {
                rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
        }
        ColorType::Grayscale => {
            if data.len() != expected_pixels {
                return Err("dados em tons de cinza do PNG inválidos".to_owned());
            }
            for &value in data {
                rgba.extend_from_slice(&[value, value, value, 255]);
            }
        }
        ColorType::Indexed => {
            return Err("PNG indexado não foi expandido".to_owned());
        }
    }
    RgbaImage::new(width, height, rgba)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn encode_rgba(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let mut output = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut output, width, height);
            encoder.set_color(ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("cabeçalho PNG válido");
            writer.write_image_data(pixels).expect("pixels PNG válidos");
        }
        output
    }

    #[test]
    fn decodes_rgba_png_to_rgba_image() {
        let png = encode_rgba(2, 1, &[10, 20, 30, 255, 40, 50, 60, 128]);
        let image = decode_png(&png).expect("PNG válido deve descodificar");
        assert_eq!(image.width, 2);
        assert_eq!(image.height, 1);
        assert_eq!(image.pixels, vec![10, 20, 30, 255, 40, 50, 60, 128]);
    }

    #[test]
    fn rejects_invalid_or_empty_png() {
        assert!(decode_png(b"not a png").is_err());
        assert!(decode_png(&[]).is_err());
    }

    #[test]
    fn decodes_generated_rgb_png() {
        let mut output = Vec::new();
        {
            let mut encoder = png::Encoder::new(Cursor::new(&mut output), 1, 1);
            encoder.set_color(ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[1, 2, 3]).unwrap();
        }
        let image = decode_png(&output).expect("PNG RGB deve descodificar");
        assert_eq!(image.pixels, vec![1, 2, 3, 255]);
    }
}
