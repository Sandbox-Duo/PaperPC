//! Leitura JPEG estática para imagens extraídas de pacotes. Sem animação.

use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
use zune_jpeg::JpegDecoder;

use crate::image::RgbaImage;

const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// Decodifica um JPEG diretamente para RGBA8.
pub fn decode_jpeg(bytes: &[u8]) -> Result<RgbaImage, String> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder
        .decode_headers()
        .map_err(|error| format!("JPEG inválido: {error}"))?;
    let info = decoder
        .info()
        .ok_or_else(|| "cabeçalho JPEG ausente".to_owned())?;
    let width = info.width as usize;
    let height = info.height as usize;
    if width == 0 || height == 0 {
        return Err("dimensões do JPEG inválidas".to_owned());
    }
    let pixels = u64::from(info.width)
        .checked_mul(u64::from(info.height))
        .ok_or_else(|| "imagem demasiado grande".to_owned())?;
    if pixels > MAX_PIXELS {
        return Err("imagem demasiado grande".to_owned());
    }
    let data = decoder
        .decode()
        .map_err(|error| format!("JPEG inválido: {error}"))?;
    if data.len() != width * height * 4 {
        return Err("dados RGBA do JPEG inválidos".to_owned());
    }
    RgbaImage::new(width as u32, height as u32, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_jpeg() {
        assert!(decode_jpeg(b"not a jpeg").is_err());
        assert!(decode_jpeg(&[]).is_err());
    }
}
