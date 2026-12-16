//! Descodificador GIF mínimo (GIF87a/GIF89a) para pré-visualização e wallpaper.
//!
//! Implementa LZW, tabelas de cor global/local, transparência, interlace e
//! disposal 0/1/2/3 sem dependências externas.

use paperpc_renderer::image::RgbaImage;

#[derive(Debug, Clone)]
pub struct GifFrame {
    pub image: RgbaImage,
    pub delay_ms: u32,
}

#[derive(Debug, Clone)]
pub struct GifImage {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<GifFrame>,
}

#[derive(Default, Clone, Copy)]
struct GraphicControl {
    disposal: u8,
    transparent: Option<u8>,
    delay_ms: u32,
}

fn read_u16(bytes: &[u8], pos: &mut usize) -> Result<u16, String> {
    if *pos + 2 > bytes.len() {
        return Err("GIF truncado".to_owned());
    }
    let value = u16::from_le_bytes([bytes[*pos], bytes[*pos + 1]]);
    *pos += 2;
    Ok(value)
}

fn read_table(bytes: &[u8], pos: &mut usize, size: usize) -> Result<Vec<[u8; 3]>, String> {
    let bytes_needed = size
        .checked_mul(3)
        .ok_or_else(|| "tabela GIF inválida".to_owned())?;
    if *pos + bytes_needed > bytes.len() {
        return Err("tabela de cores GIF truncada".to_owned());
    }
    let mut table = Vec::with_capacity(size);
    for _ in 0..size {
        table.push([bytes[*pos], bytes[*pos + 1], bytes[*pos + 2]]);
        *pos += 3;
    }
    Ok(table)
}

fn skip_sub_blocks(bytes: &[u8], pos: &mut usize) -> Result<(), String> {
    loop {
        if *pos >= bytes.len() {
            return Err("bloco GIF truncado".to_owned());
        }
        let len = bytes[*pos] as usize;
        *pos += 1;
        if len == 0 {
            return Ok(());
        }
        if *pos + len > bytes.len() {
            return Err("sub-bloco GIF truncado".to_owned());
        }
        *pos += len;
    }
}

fn read_sub_blocks(bytes: &[u8], pos: &mut usize) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    loop {
        if *pos >= bytes.len() {
            return Err("dados de imagem GIF truncados".to_owned());
        }
        let len = bytes[*pos] as usize;
        *pos += 1;
        if len == 0 {
            return Ok(output);
        }
        if *pos + len > bytes.len() {
            return Err("sub-bloco de imagem GIF truncado".to_owned());
        }
        output.extend_from_slice(&bytes[*pos..*pos + len]);
        *pos += len;
    }
}

fn lzw_decode(data: &[u8], min_code_size: u8) -> Result<Vec<u8>, String> {
    if !(2..=11).contains(&min_code_size) {
        return Err(format!("GIF com min_code_size inválido: {min_code_size}"));
    }
    let clear_code = 1usize << min_code_size;
    let end_code = clear_code + 1;
    let mut dictionary: Vec<Vec<u8>> = (0..clear_code).map(|index| vec![index as u8]).collect();
    dictionary.push(Vec::new());
    dictionary.push(Vec::new());
    let mut code_size = u32::from(min_code_size) + 1;
    let mut next_code = end_code + 1;

    let mut output = Vec::new();
    let mut bit_buffer: u32 = 0;
    let mut bit_count: u32 = 0;
    let mut data_index = 0usize;
    let mut previous: Option<Vec<u8>> = None;

    while let Some(code) = (|| -> Option<usize> {
        while bit_count < code_size {
            if data_index >= data.len() {
                return None;
            }
            bit_buffer |= u32::from(data[data_index]) << bit_count;
            data_index += 1;
            bit_count += 8;
        }
        let mask = (1u32 << code_size) - 1;
        let code = (bit_buffer & mask) as usize;
        bit_buffer >>= code_size;
        bit_count -= code_size;
        Some(code)
    })() {
        if code == clear_code {
            dictionary.truncate(clear_code + 2);
            code_size = u32::from(min_code_size) + 1;
            next_code = end_code + 1;
            previous = None;
            continue;
        }
        if code == end_code {
            break;
        }
        let entry = if code < dictionary.len() && code != clear_code && code != end_code {
            dictionary[code].clone()
        } else if code == next_code {
            let Some(prev) = &previous else {
                return Err("código LZW GIF inválido".to_owned());
            };
            let mut entry = prev.clone();
            entry.push(prev[0]);
            entry
        } else {
            // Alguns GIFs referenciam códigos ainda não definidos; termina.
            break;
        };
        output.extend_from_slice(&entry);
        if let Some(prev) = &previous {
            if dictionary.len() < 4096 {
                let mut new_entry = prev.clone();
                new_entry.push(entry[0]);
                dictionary.push(new_entry);
                next_code += 1;
                if next_code == (1usize << code_size) && code_size < 12 {
                    code_size += 1;
                }
            }
        }
        previous = Some(entry);
        if output.len() > 64 * 1024 * 1024 {
            return Err("frame GIF demasiado grande".to_owned());
        }
    }
    Ok(output)
}

fn interlace_row(row: usize, height: usize) -> usize {
    let mut index = 0usize;
    for (start, step) in [(0usize, 8usize), (4, 8), (2, 4), (1, 2)] {
        let mut y = start;
        while y < height {
            if index == row {
                return y;
            }
            y += step;
            index += 1;
        }
    }
    row.min(height.saturating_sub(1))
}

pub fn decode_gif(bytes: &[u8]) -> Result<GifImage, String> {
    decode_gif_with_limit(bytes, None)
}

/// Descodifica apenas o primeiro frame (miniaturas/pré-visualização).
pub fn decode_gif_first_frame(bytes: &[u8]) -> Result<GifImage, String> {
    decode_gif_with_limit(bytes, Some(1))
}

fn decode_gif_with_limit(bytes: &[u8], frame_limit: Option<usize>) -> Result<GifImage, String> {
    if bytes.len() < 13 || (&bytes[0..6] != b"GIF87a" && &bytes[0..6] != b"GIF89a") {
        return Err("ficheiro GIF inválido".to_owned());
    }
    let mut pos = 6usize;
    let width = read_u16(bytes, &mut pos)? as u32;
    let height = read_u16(bytes, &mut pos)? as u32;
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err("dimensões GIF inválidas".to_owned());
    }
    let packed = bytes[pos];
    let background_index = bytes[pos + 1];
    pos += 3;
    let global_table = if packed & 0x80 != 0 {
        let size = 1usize << ((packed & 0x07) + 1);
        Some(read_table(bytes, &mut pos, size)?)
    } else {
        None
    };
    let background = global_table
        .as_ref()
        .and_then(|table| table.get(usize::from(background_index)).copied())
        .map(|[r, g, b]| [r, g, b, 255])
        .unwrap_or([0, 0, 0, 255]);
    let mut canvas = vec![0u8; (width * height * 4) as usize];
    for pixel in canvas.chunks_exact_mut(4) {
        pixel.copy_from_slice(&background);
    }
    let mut frames: Vec<GifFrame> = Vec::new();
    let mut control = GraphicControl::default();
    let mut saved_canvas: Option<Vec<u8>> = None;

    while pos < bytes.len() {
        let introducer = bytes[pos];
        pos += 1;
        match introducer {
            0x3B => break,
            0x21 => {
                if pos >= bytes.len() {
                    return Err("extensão GIF truncada".to_owned());
                }
                let label = bytes[pos];
                pos += 1;
                if label == 0xF9 {
                    if pos >= bytes.len() {
                        return Err("extensão de controlo GIF truncada".to_owned());
                    }
                    let size = bytes[pos] as usize;
                    pos += 1;
                    if size < 4 || pos + size > bytes.len() {
                        return Err("extensão de controlo GIF inválida".to_owned());
                    }
                    let gce_packed = bytes[pos];
                    let delay = u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]);
                    let transparent_index = bytes[pos + 3];
                    control = GraphicControl {
                        disposal: (gce_packed >> 2) & 0x07,
                        transparent: (gce_packed & 0x01 != 0).then_some(transparent_index),
                        delay_ms: {
                            let ms = u32::from(delay) * 10;
                            if ms == 0 {
                                100
                            } else {
                                ms
                            }
                        },
                    };
                    pos += size;
                    skip_sub_blocks(bytes, &mut pos)?;
                } else {
                    skip_sub_blocks(bytes, &mut pos)?;
                    control = GraphicControl::default();
                }
            }
            0x2C => {
                if pos + 9 > bytes.len() {
                    return Err("descritor de imagem GIF truncado".to_owned());
                }
                let left = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as i32;
                let top = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as i32;
                let image_width = u16::from_le_bytes([bytes[pos + 4], bytes[pos + 5]]) as usize;
                let image_height = u16::from_le_bytes([bytes[pos + 6], bytes[pos + 7]]) as usize;
                let image_packed = bytes[pos + 8];
                pos += 9;
                if image_width == 0 || image_height == 0 {
                    return Err("imagem GIF com dimensões inválidas".to_owned());
                }
                let local_table = if image_packed & 0x80 != 0 {
                    let size = 1usize << ((image_packed & 0x07) + 1);
                    Some(read_table(bytes, &mut pos, size)?)
                } else {
                    None
                };
                let palette = local_table
                    .as_ref()
                    .or(global_table.as_ref())
                    .ok_or_else(|| "GIF sem tabela de cores".to_owned())?;
                if pos >= bytes.len() {
                    return Err("dados LZW GIF em falta".to_owned());
                }
                let min_code_size = bytes[pos];
                pos += 1;
                let compressed = read_sub_blocks(bytes, &mut pos)?;
                let decoded = lzw_decode(&compressed, min_code_size)?;
                if decoded.len() < image_width * image_height {
                    return Err("frame GIF incompleto".to_owned());
                }
                if control.disposal == 3 {
                    saved_canvas = Some(canvas.clone());
                }
                let interlaced = image_packed & 0x40 != 0;
                for row in 0..image_height {
                    let target_row = if interlaced {
                        interlace_row(row, image_height)
                    } else {
                        row
                    };
                    let target_y = top + target_row as i32;
                    if target_y < 0 || target_y >= height as i32 {
                        continue;
                    }
                    for column in 0..image_width {
                        let target_x = left + column as i32;
                        if target_x < 0 || target_x >= width as i32 {
                            continue;
                        }
                        let palette_index = decoded[row * image_width + column];
                        if control.transparent == Some(palette_index) {
                            continue;
                        }
                        let Some([r, g, b]) = palette.get(usize::from(palette_index)).copied()
                        else {
                            continue;
                        };
                        let offset = ((target_y as u32 * width + target_x as u32) * 4) as usize;
                        canvas[offset..offset + 4].copy_from_slice(&[r, g, b, 255]);
                    }
                }
                let image = RgbaImage::new(width, height, canvas.clone())?;
                frames.push(GifFrame {
                    image,
                    delay_ms: control.delay_ms.max(20),
                });
                if frame_limit.is_some_and(|limit| frames.len() >= limit) {
                    break;
                }
                match control.disposal {
                    2 => {
                        for y in top.max(0)..(top + image_height as i32).min(height as i32) {
                            for x in left.max(0)..(left + image_width as i32).min(width as i32) {
                                let offset = ((y as u32 * width + x as u32) * 4) as usize;
                                canvas[offset..offset + 4].copy_from_slice(&background);
                            }
                        }
                    }
                    3 => {
                        if let Some(previous) = saved_canvas.take() {
                            canvas = previous;
                        }
                    }
                    _ => {}
                }
                control = GraphicControl::default();
                saved_canvas = None;
                if frames.len() > 2000 {
                    return Err("GIF com demasiados frames".to_owned());
                }
            }
            0x00 => {}
            _ => return Err(format!("bloco GIF desconhecido: 0x{introducer:02X}")),
        }
    }
    if frames.is_empty() {
        return Err("GIF sem frames".to_owned());
    }
    Ok(GifImage {
        width,
        height,
        frames,
    })
}

pub fn decode_gif_file(path: &std::path::Path) -> Result<GifImage, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))?;
    decode_gif(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_header() {
        assert!(decode_gif(b"not a gif").is_err());
    }
}
