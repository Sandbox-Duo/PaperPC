//! Leitor BMP mínimo (BI_RGB, 24/32 bpp), puro e sem GDI.
//!
//! O protótipo GDI continua a usar `LoadImageW`; este módulo existe para o
//! backend GPU poder carregar a mesma imagem sem depender do Windows.

use crate::image::RgbaImage;

const HEADER_SIZE: usize = 54;
const MAX_PIXELS: usize = 64 * 1024 * 1024;

fn u16_at(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice: [u8; 2] = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| "BMP truncado".to_owned())?
        .try_into()
        .map_err(|_| "BMP truncado".to_owned())?;
    Ok(u16::from_le_bytes(slice))
}

fn u32_at(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "BMP truncado".to_owned())?
        .try_into()
        .map_err(|_| "BMP truncado".to_owned())?;
    Ok(u32::from_le_bytes(slice))
}

fn i32_at(bytes: &[u8], offset: usize) -> Result<i32, String> {
    Ok(u32_at(bytes, offset)? as i32)
}

/// Converte um BMP em RGBA8, com a primeira linha no topo da imagem.
pub fn decode_bmp(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.len() < HEADER_SIZE || &bytes[..2] != b"BM" {
        return Err("não é um BMP válido".to_owned());
    }
    let pixel_offset = u32_at(bytes, 10)? as usize;
    let dib_size = u32_at(bytes, 14)?;
    if dib_size < 40 {
        return Err("cabeçalho DIB não suportado".to_owned());
    }
    let pixel_data_start = 14usize
        .checked_add(dib_size as usize)
        .ok_or_else(|| "cabeçalho DIB demasiado grande".to_owned())?;
    if pixel_data_start > bytes.len() {
        return Err("cabeçalho DIB truncado".to_owned());
    }
    if pixel_offset < pixel_data_start {
        return Err("offset dos pixels sobrepõe o cabeçalho".to_owned());
    }
    let width = i32_at(bytes, 18)?;
    let raw_height = i32_at(bytes, 22)?;
    let bpp = u16_at(bytes, 28)?;
    let compression = u32_at(bytes, 30)?;

    if width <= 0 || raw_height == 0 {
        return Err("dimensões do BMP inválidas".to_owned());
    }
    if compression != 0 {
        return Err("apenas BMP sem compressão é suportado".to_owned());
    }
    if !matches!(bpp, 24 | 32) {
        return Err(format!("profundidade de {bpp} bits não é suportada"));
    }

    let width = width as usize;
    let height = raw_height.unsigned_abs() as usize;
    let pixel_bytes = (bpp / 8) as usize;
    let row_size = width
        .checked_mul(pixel_bytes)
        .and_then(|value| value.checked_add(3))
        .map(|value| value / 4 * 4)
        .ok_or_else(|| "linha do BMP demasiado grande".to_owned())?;
    let needed = pixel_offset
        .checked_add(
            row_size
                .checked_mul(height)
                .ok_or_else(|| "imagem demasiado grande".to_owned())?,
        )
        .ok_or_else(|| "imagem demasiado grande".to_owned())?;
    if needed > bytes.len() {
        return Err("dados de pixels do BMP incompletos".to_owned());
    }
    if width
        .checked_mul(height)
        .ok_or_else(|| "imagem demasiado grande".to_owned())?
        > MAX_PIXELS
    {
        return Err("imagem demasiado grande".to_owned());
    }

    let top_down = raw_height < 0;
    let mut pixels = Vec::with_capacity(width * height * 4);
    for output_row in 0..height {
        let source_row = if top_down {
            output_row
        } else {
            height - 1 - output_row
        };
        let start = pixel_offset + source_row * row_size;
        for column in 0..width {
            let base = start + column * pixel_bytes;
            let blue = bytes[base];
            let green = bytes[base + 1];
            let red = bytes[base + 2];
            let alpha = if bpp == 32 { bytes[base + 3] } else { 255 };
            pixels.extend_from_slice(&[red, green, blue, alpha]);
        }
    }

    RgbaImage::new(width as u32, height as u32, pixels)
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn tiny_bmp(height: i32) -> Vec<u8> {
        let width = 2i32;
        let rows = height.unsigned_abs() as usize;
        let row_size = 8usize; // 2 pixels * 3 bytes + 2 bytes de padding
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"BM");
        bytes.extend_from_slice(&(70u32 + row_size as u32 * rows as u32 - 8).to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&54u32.to_le_bytes());
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&24u16.to_le_bytes());
        for value in [0u32, 0, 0, 0, 0, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let first = [0u8, 0, 255, 0, 0, 255, 0, 0]; // vermelho
        let second = [0u8, 255, 0, 0, 255, 0, 0, 0]; // verde
                                                     // A primeira linha no ficheiro é sempre a de cima: com altura negativa
                                                     // o Windows/BMP indica top-down; com altura positiva, bottom-up.
        for row in 0..rows {
            bytes.extend_from_slice(if row == 0 { &first } else { &second });
        }
        bytes
    }

    fn temp_bmp(bytes: &[u8], name: &str) -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "paperpc-bmp-{name}-{stamp}-{}.bmp",
            std::process::id()
        ));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn decodes_bottom_up_bmp_to_top_down_rgba() {
        let image = decode_bmp(&tiny_bmp(2)).expect("BMP pequeno deve decodificar");
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(image.pixel(0, 0), Some([0, 255, 0, 255]));
        assert_eq!(image.pixel(0, 1), Some([255, 0, 0, 255]));
    }

    #[test]
    fn decodes_top_down_bmp() {
        let image = decode_bmp(&tiny_bmp(-2)).expect("BMP top-down deve decodificar");
        assert_eq!(image.pixel(0, 0), Some([255, 0, 0, 255]));
    }

    #[test]
    fn rejects_invalid_headers() {
        assert!(decode_bmp(b"not a bmp").is_err());
        let mut bytes = tiny_bmp(1);
        bytes[28..30].copy_from_slice(&8u16.to_le_bytes());
        assert!(decode_bmp(&bytes).is_err());
        let mut bytes = tiny_bmp(1);
        bytes[30..34].copy_from_slice(&1u32.to_le_bytes());
        assert!(decode_bmp(&bytes).is_err());
        let mut bytes = tiny_bmp(1);
        bytes[10..14].copy_from_slice(&53u32.to_le_bytes());
        assert!(decode_bmp(&bytes).is_err());
    }

    #[test]
    fn file_roundtrip_uses_pure_decoder() {
        let bytes = tiny_bmp(2);
        let path = temp_bmp(&bytes, "roundtrip");
        let loaded = decode_bmp(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(loaded.pixel(1, 0), Some([0, 255, 0, 255]));
        let _ = std::fs::remove_file(path);
    }
}
