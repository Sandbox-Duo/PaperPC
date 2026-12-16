//! Transformações de coordenadas de textura para os shaders do PaperPC.
//!
//! O shader amostra `uv * scale + offset`. Fora de `[0, 1]` devolve a cor de
//! fundo, o que implementa as barras do `Contain` sem distorção.

/// Parâmetros enviados ao shader para cada frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvTransform {
    pub scale: [f32; 2],
    pub offset: [f32; 2],
}

/// Preenche o destino e corta o excedente, mantendo a proporção.
pub fn cover(image_w: u32, image_h: u32, target_w: u32, target_h: u32) -> Option<UvTransform> {
    if image_w == 0 || image_h == 0 || target_w == 0 || target_h == 0 {
        return None;
    }
    let (iw, ih) = (f64::from(image_w), f64::from(image_h));
    let (tw, th) = (f64::from(target_w), f64::from(target_h));
    let scale = (tw / iw).max(th / ih);
    let src_w = tw / scale;
    let src_h = th / scale;
    Some(UvTransform {
        scale: [(src_w / iw) as f32, (src_h / ih) as f32],
        offset: [
            ((iw - src_w) / 2.0 / iw) as f32,
            ((ih - src_h) / 2.0 / ih) as f32,
        ],
    })
}

/// Mostra a imagem inteira, centrada, com barras de fundo sem distorção.
pub fn contain(image_w: u32, image_h: u32, target_w: u32, target_h: u32) -> Option<UvTransform> {
    if image_w == 0 || image_h == 0 || target_w == 0 || target_h == 0 {
        return None;
    }
    let (iw, ih) = (f64::from(image_w), f64::from(image_h));
    let (tw, th) = (f64::from(target_w), f64::from(target_h));
    let scale = (tw / iw).min(th / ih);
    let dst_w = iw * scale;
    let dst_h = ih * scale;
    let dx = (tw - dst_w) / 2.0;
    let dy = (th - dst_h) / 2.0;
    Some(UvTransform {
        scale: [(tw / dst_w) as f32, (th / dst_h) as f32],
        offset: [(-dx / dst_w) as f32, (-dy / dst_h) as f32],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_keeps_aspect_and_centers_crop() {
        let uv = cover(100, 100, 200, 100).unwrap();
        assert!((uv.scale[0] - 1.0).abs() < f32::EPSILON);
        assert!((uv.scale[1] - 0.5).abs() < f32::EPSILON);
        assert!((uv.offset[1] - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn contain_adds_bars_without_distortion() {
        let uv = contain(200, 100, 100, 100).unwrap();
        assert!((uv.scale[0] - 1.0).abs() < f32::EPSILON);
        assert!((uv.scale[1] - 2.0).abs() < f32::EPSILON);
        assert!((uv.offset[1] + 0.5).abs() < f32::EPSILON);
        // O intervalo visível da imagem mantém a proporção 2:1.
        assert!((uv.scale[0] / uv.scale[1] - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn rejects_empty_dimensions() {
        assert!(cover(0, 10, 20, 20).is_none());
        assert!(contain(10, 10, 0, 20).is_none());
    }
}
