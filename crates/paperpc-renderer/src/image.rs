//! Imagem RGBA em memória, independente de backend e de APIs do Windows.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFit {
    Cover,
    Contain,
}

/// Pixels RGBA8 com as linhas ordenadas de cima para baixo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err("dimensões da imagem inválidas".to_owned());
        }
        let expected = width as usize * height as usize * 4;
        if pixels.len() != expected {
            return Err(format!(
                "esperados {expected} bytes de pixels, recebidos {}",
                pixels.len()
            ));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Ajusta a imagem à resolução de saída, preservando a proporção.
    pub fn fit_to_resolution(
        &self,
        target_width: u32,
        target_height: u32,
        fit: ImageFit,
        background: [u8; 4],
    ) -> Result<Self, String> {
        if target_width == 0 || target_height == 0 {
            return Err("dimensões do destino inválidas".to_owned());
        }
        let expected = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| "dimensões da imagem inválidas".to_owned())?;
        if self.width == 0 || self.height == 0 || self.pixels.len() != expected {
            return Err("dados da imagem inválidos".to_owned());
        }

        let output_len = (target_width as usize)
            .checked_mul(target_height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| "dimensões da imagem redimensionada inválidas".to_owned())?;
        let mut pixels = vec![0u8; output_len];
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.copy_from_slice(&background);
        }

        let target_aspect = f64::from(target_width) / f64::from(target_height);
        let source_aspect = f64::from(self.width) / f64::from(self.height);
        let (
            source_left,
            source_top,
            source_width,
            source_height,
            dest_left,
            dest_top,
            dest_width,
            dest_height,
        ) = match fit {
            ImageFit::Cover if source_aspect > target_aspect => {
                let source_width = f64::from(self.height) * target_aspect;
                (
                    (f64::from(self.width) - source_width) / 2.0,
                    0.0,
                    source_width,
                    f64::from(self.height),
                    0,
                    0,
                    target_width,
                    target_height,
                )
            }
            ImageFit::Cover => {
                let source_height = f64::from(self.width) / target_aspect;
                (
                    0.0,
                    (f64::from(self.height) - source_height) / 2.0,
                    f64::from(self.width),
                    source_height,
                    0,
                    0,
                    target_width,
                    target_height,
                )
            }
            ImageFit::Contain => {
                let scale = (f64::from(target_width) / f64::from(self.width))
                    .min(f64::from(target_height) / f64::from(self.height));
                let dest_width = ((f64::from(self.width) * scale).round() as u32)
                    .max(1)
                    .min(target_width);
                let dest_height = ((f64::from(self.height) * scale).round() as u32)
                    .max(1)
                    .min(target_height);
                (
                    0.0,
                    0.0,
                    f64::from(self.width),
                    f64::from(self.height),
                    (target_width - dest_width) / 2,
                    (target_height - dest_height) / 2,
                    dest_width,
                    dest_height,
                )
            }
        };

        let x_weights = (0..dest_width)
            .map(|x| axis_weights(x, source_left, source_width, dest_width, self.width))
            .collect::<Vec<_>>();
        let y_weights = (0..dest_height)
            .map(|y| axis_weights(y, source_top, source_height, dest_height, self.height))
            .collect::<Vec<_>>();

        for (local_y, row_weights) in y_weights.iter().enumerate() {
            let target_y = dest_top as usize + local_y;
            for (local_x, column_weights) in x_weights.iter().enumerate() {
                let target_x = dest_left as usize + local_x;
                let target = (target_y * target_width as usize + target_x) * 4;
                let mut channels = [0.0f64; 4];
                for &(source_y, y_weight) in row_weights {
                    for &(source_x, x_weight) in column_weights {
                        let source =
                            (source_y as usize * self.width as usize + source_x as usize) * 4;
                        let weight = x_weight * y_weight;
                        for (channel, value) in channels.iter_mut().enumerate() {
                            *value += f64::from(self.pixels[source + channel]) * weight;
                        }
                    }
                }
                for (channel, value) in channels.into_iter().enumerate() {
                    pixels[target + channel] = value.round().clamp(0.0, 255.0) as u8;
                }
            }
        }

        Self::new(target_width, target_height, pixels)
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let start = (y as usize * self.width as usize + x as usize) * 4;
        Some([
            self.pixels[start],
            self.pixels[start + 1],
            self.pixels[start + 2],
            self.pixels[start + 3],
        ])
    }
}

/// Peso da janela bicúbica Mitchell-Netravali (B=1/3, C=1/3) para uma
/// distância normalizada `t` em relação ao centro da amostra.
fn mitchell(t: f64) -> f64 {
    const B: f64 = 1.0 / 3.0;
    const C: f64 = 1.0 / 3.0;
    let x = t.abs();
    if x < 1.0 {
        ((12.0 - 9.0 * B - 6.0 * C) * x.powi(3)
            + (-18.0 + 12.0 * B + 6.0 * C) * x.powi(2)
            + (6.0 - 2.0 * B))
            / 6.0
    } else if x < 2.0 {
        ((-B - 6.0 * C) * x.powi(3)
            + (6.0 * B + 30.0 * C) * x.powi(2)
            + (-12.0 * B - 48.0 * C) * x
            + (8.0 * B + 24.0 * C))
            / 6.0
    } else {
        0.0
    }
}

/// Pesos de amostragem num eixo.
///
/// A redução integra a área de origem numa caixa 1:1 (média ponderada);
/// a ampliação usa uma janela bicúbica Mitchell-Netravali (B=C=1/3), que
/// interpola e acentua o contraste sem produzir os halos fortes do Catmull-Rom.
/// Uma transformação 1:1 copia o pixel exato.
fn axis_weights(
    index: u32,
    source_start: f64,
    source_length: f64,
    output_length: u32,
    source_limit: u32,
) -> Vec<(u32, f64)> {
    let scale = source_length / f64::from(output_length);
    if scale >= 1.0 {
        let start = source_start + f64::from(index) * scale;
        let end = start + scale;
        (start.floor() as u32..(end.ceil() as u32).min(source_limit))
            .filter_map(|source_index| {
                let overlap = (end.min(f64::from(source_index + 1))
                    - start.max(f64::from(source_index)))
                .max(0.0);
                (overlap > 0.0).then_some((source_index, overlap / scale))
            })
            .collect()
    } else {
        let center = source_start + (f64::from(index) + 0.5) * scale - 0.5;
        let first = (center - 2.0).floor() as i64;
        let last = (center + 2.0).ceil() as i64;
        let mut weights: Vec<(u32, f64)> = Vec::with_capacity(4);
        let mut total = 0.0;
        for source_index in first..=last {
            if source_index < 0 || source_index >= i64::from(source_limit) {
                continue;
            }
            let distance = center - source_index as f64;
            let weight = mitchell(distance);
            if weight != 0.0 {
                weights.push((source_index as u32, weight));
                total += weight;
            }
        }
        if weights.is_empty() {
            let fallback = center.round().clamp(0.0, f64::from(source_limit - 1)) as u32;
            return vec![(fallback, 1.0)];
        }
        // Normaliza e filtra resíduos numéricos.
        for (_, weight) in &mut weights {
            *weight /= total;
        }
        weights
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_pixel_count() {
        assert!(RgbaImage::new(2, 2, vec![0; 15]).is_err());
        assert!(RgbaImage::new(0, 2, Vec::new()).is_err());
        let image = RgbaImage::new(2, 2, vec![255; 16]).unwrap();
        assert_eq!(image.pixel(1, 1), Some([255, 255, 255, 255]));
        assert_eq!(image.pixel(2, 0), None);
    }

    #[test]
    fn fits_image_to_exact_monitor_resolution() {
        let image = RgbaImage::new(4, 2, vec![255; 4 * 2 * 4]).unwrap();
        let fitted = image
            .fit_to_resolution(2, 3, ImageFit::Contain, [0, 0, 0, 255])
            .unwrap();
        assert_eq!((fitted.width, fitted.height), (2, 3));
        assert_eq!(fitted.pixel(0, 0), Some([0, 0, 0, 255]));
        assert_eq!(fitted.pixel(0, 1), Some([255, 255, 255, 255]));
        assert_eq!(fitted.pixel(0, 2), Some([0, 0, 0, 255]));
    }

    #[test]
    fn downscale_averages_source_pixels_for_smooth_quality() {
        let image = RgbaImage::new(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]).unwrap();
        let reduced = image
            .fit_to_resolution(1, 1, ImageFit::Cover, [0, 0, 0, 255])
            .unwrap();
        assert_eq!(reduced.pixel(0, 0), Some([128, 128, 128, 255]));
    }

    #[test]
    fn cover_crops_the_center_to_match_the_monitor_aspect() {
        let pixels = (0..4)
            .flat_map(|x| [x * 50, 0, 0, 255])
            .chain((0..4).flat_map(|x| [x * 50, 0, 0, 255]))
            .map(|value| value as u8)
            .collect();
        let image = RgbaImage::new(4, 2, pixels).unwrap();
        let fitted = image
            .fit_to_resolution(1, 2, ImageFit::Cover, [0, 0, 0, 255])
            .unwrap();
        assert_eq!(fitted.pixel(0, 0), Some([75, 0, 0, 255]));
        assert_eq!(fitted.pixel(0, 1), Some([75, 0, 0, 255]));
    }

    #[test]
    fn upscales_with_bicubic_interpolation_and_rejects_invalid_input() {
        let image = RgbaImage::new(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]).unwrap();
        let enlarged = image
            .fit_to_resolution(4, 2, ImageFit::Contain, [0, 0, 0, 255])
            .unwrap();
        assert_eq!((enlarged.width, enlarged.height), (4, 2));
        // A janela bicúbica (Mitchell-Netravali B=C=1/3) preserva a
        // continuidade e calcula amostras intermédias distintas do bilinear.
        let left = enlarged.pixel(1, 0).unwrap()[0];
        let right = enlarged.pixel(2, 0).unwrap()[0];
        assert!(
            (left as i32 - right as i32).abs() >= 100,
            "a transição entre os extremos deve ser suave e simétrica: {left}, {right}"
        );
        assert!(left > 0 && right < 255);
        // As margens mantêm os extremos da origem.
        assert_eq!(enlarged.pixel(0, 0), Some([0, 0, 0, 255]));
        assert_eq!(enlarged.pixel(3, 0), Some([255, 255, 255, 255]));

        let image = RgbaImage::new(1, 1, vec![255; 4]).unwrap();
        assert!(image
            .fit_to_resolution(0, 1, ImageFit::Cover, [0, 0, 0, 255])
            .is_err());

        let invalid = RgbaImage {
            width: 2,
            height: 2,
            pixels: vec![0; 4],
        };
        assert!(invalid
            .fit_to_resolution(1, 1, ImageFit::Cover, [0, 0, 0, 255])
            .is_err());
    }
}
