//! Protótipo de imagem estática com GDI, sem gestão de janela nem loop de frame.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, DeleteDC, DeleteObject, GetObjectW, GetPixel, SelectObject,
    SetStretchBltMode, StretchBlt, BITMAP, HALFTONE, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{LoadImageW, IMAGE_BITMAP, LR_LOADFROMFILE};

/// Como a imagem ocupa a área de destino.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Preenche o destino e corta o excedente, mantendo a proporção.
    Cover,
    /// Cabe inteira no destino, com barras, mantendo a proporção.
    Contain,
}

/// Coordenadas de origem e destino para um `StretchBlt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blit {
    pub src_x: i32,
    pub src_y: i32,
    pub src_w: i32,
    pub src_h: i32,
    pub dst_x: i32,
    pub dst_y: i32,
    pub dst_w: i32,
    pub dst_h: i32,
}

/// Calcula o recorte necessário para preencher o destino sem distorção.
pub fn fit_cover(image_w: i32, image_h: i32, target_w: i32, target_h: i32) -> Option<Blit> {
    if image_w <= 0 || image_h <= 0 || target_w <= 0 || target_h <= 0 {
        return None;
    }
    let scale =
        (f64::from(target_w) / f64::from(image_w)).max(f64::from(target_h) / f64::from(image_h));
    let src_w = (f64::from(target_w) / scale)
        .round()
        .clamp(1.0, f64::from(image_w)) as i32;
    let src_h = (f64::from(target_h) / scale)
        .round()
        .clamp(1.0, f64::from(image_h)) as i32;
    Some(Blit {
        src_x: ((f64::from(image_w) - f64::from(src_w)) / 2.0).round() as i32,
        src_y: ((f64::from(image_h) - f64::from(src_h)) / 2.0).round() as i32,
        src_w,
        src_h,
        dst_x: 0,
        dst_y: 0,
        dst_w: target_w,
        dst_h: target_h,
    })
}

/// Calcula a área centrada para mostrar a imagem inteira sem distorção.
pub fn fit_contain(image_w: i32, image_h: i32, target_w: i32, target_h: i32) -> Option<Blit> {
    if image_w <= 0 || image_h <= 0 || target_w <= 0 || target_h <= 0 {
        return None;
    }
    let scale =
        (f64::from(target_w) / f64::from(image_w)).min(f64::from(target_h) / f64::from(image_h));
    let dst_w = (f64::from(image_w) * scale).round().max(1.0) as i32;
    let dst_h = (f64::from(image_h) * scale).round().max(1.0) as i32;
    Some(Blit {
        src_x: 0,
        src_y: 0,
        src_w: image_w,
        src_h: image_h,
        dst_x: (target_w - dst_w) / 2,
        dst_y: (target_h - dst_h) / 2,
        dst_w,
        dst_h,
    })
}

/// Bitmap carregado em memória. Não desenha nada até lhe ser pedido um pixel
/// ou um blit para um contexto de dispositivo.
pub struct StaticImage {
    bitmap: HBITMAP,
    width: i32,
    height: i32,
}

impl StaticImage {
    pub fn load(path: &Path) -> Result<Self, String> {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe {
            LoadImageW(
                std::ptr::null_mut(),
                wide.as_ptr() as PCWSTR,
                IMAGE_BITMAP,
                0,
                0,
                LR_LOADFROMFILE,
            )
        };
        if handle.is_null() {
            return Err(format!(
                "não foi possível carregar '{}': {}",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }

        let mut info = BITMAP::default();
        let read = unsafe {
            GetObjectW(
                handle as HGDIOBJ,
                std::mem::size_of::<BITMAP>() as i32,
                &mut info as *mut _ as *mut c_void,
            )
        };
        if read == 0 {
            unsafe {
                DeleteObject(handle as HGDIOBJ);
            }
            return Err(format!(
                "não foi possível inspecionar '{}': {}",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }

        Ok(Self {
            bitmap: handle,
            width: info.bmWidth,
            height: info.bmHeight,
        })
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// Lê um pixel RGB de um contexto de dispositivo em memória.
    pub fn pixel(&self, x: i32, y: i32) -> Result<(u8, u8, u8), String> {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return Err(format!("coordenada ({x}, {y}) fora da imagem"));
        }

        let dc: HDC = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
        if dc.is_null() {
            return Err(format!(
                "CreateCompatibleDC falhou: {}",
                std::io::Error::last_os_error()
            ));
        }

        let previous = unsafe { SelectObject(dc, self.bitmap as HGDIOBJ) };
        let color = unsafe { GetPixel(dc, x, y) };
        unsafe {
            SelectObject(dc, previous);
            DeleteDC(dc);
        }

        if color == 0xFFFF_FFFF {
            return Err(format!("não foi possível ler o pixel ({x}, {y})"));
        }
        Ok((
            (color & 0xFF) as u8,
            ((color >> 8) & 0xFF) as u8,
            ((color >> 16) & 0xFF) as u8,
        ))
    }

    /// Copia a imagem para um contexto de dispositivo de destino.
    pub fn draw(&self, target: HDC, x: i32, y: i32) -> Result<(), String> {
        let source = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
        if source.is_null() {
            return Err("CreateCompatibleDC falhou ao desenhar".to_owned());
        }
        let previous = unsafe { SelectObject(source, self.bitmap as HGDIOBJ) };
        let copied =
            unsafe { BitBlt(target, x, y, self.width, self.height, source, 0, 0, SRCCOPY) };
        unsafe {
            SelectObject(source, previous);
            DeleteDC(source);
        }
        if copied == 0 {
            return Err("BitBlt falhou ao desenhar".to_owned());
        }
        Ok(())
    }

    /// Desenha a imagem ajustada à área de destino, sem distorção.
    pub fn draw_fitted(
        &self,
        target: HDC,
        target_w: i32,
        target_h: i32,
        fit: Fit,
    ) -> Result<(), String> {
        let blit = match fit {
            Fit::Cover => fit_cover(self.width, self.height, target_w, target_h),
            Fit::Contain => fit_contain(self.width, self.height, target_w, target_h),
        }
        .ok_or_else(|| "área de destino inválida".to_owned())?;

        let source = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
        if source.is_null() {
            return Err("CreateCompatibleDC falhou ao ajustar".to_owned());
        }
        let previous = unsafe { SelectObject(source, self.bitmap as HGDIOBJ) };
        unsafe {
            SetStretchBltMode(target, HALFTONE);
        }
        let copied = unsafe {
            StretchBlt(
                target, blit.dst_x, blit.dst_y, blit.dst_w, blit.dst_h, source, blit.src_x,
                blit.src_y, blit.src_w, blit.src_h, SRCCOPY,
            )
        };
        unsafe {
            SelectObject(source, previous);
            DeleteDC(source);
        }
        if copied == 0 {
            return Err("StretchBlt falhou ao ajustar".to_owned());
        }
        Ok(())
    }
}

impl Drop for StaticImage {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.bitmap as HGDIOBJ);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn tiny_bmp() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"BM");
        bytes.extend_from_slice(&70u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&54u32.to_le_bytes());
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&2i32.to_le_bytes());
        bytes.extend_from_slice(&2i32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&24u16.to_le_bytes());
        for value in [0u32, 0, 0, 0, 0, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        // Linha inferior vermelha, linha superior verde (BGR + padding).
        bytes.extend_from_slice(&[0, 0, 255, 0, 0, 255, 0, 0]);
        bytes.extend_from_slice(&[0, 255, 0, 0, 255, 0, 0, 0]);
        bytes
    }

    #[test]
    fn loads_and_reads_a_static_bitmap() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("paperpc-image-{}-{stamp}.bmp", std::process::id()));
        std::fs::write(&path, tiny_bmp()).unwrap();

        let image = StaticImage::load(&path).expect("BMP válido deve carregar");
        assert_eq!((image.width(), image.height()), (2, 2));
        assert_ne!(image.pixel(0, 0).unwrap(), image.pixel(1, 1).unwrap());
        assert!(image.pixel(-1, 0).is_err());

        drop(image);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn cover_crops_without_distorting() {
        let blit = fit_cover(100, 100, 200, 100).unwrap();
        assert_eq!((blit.dst_w, blit.dst_h), (200, 100));
        assert_eq!((blit.src_w, blit.src_h), (100, 50));
        assert_eq!(blit.src_y, 25);
        // A proporção da origem cortada é igual à do destino.
        assert_eq!(blit.src_w * blit.dst_h, blit.src_h * blit.dst_w);
    }

    #[test]
    fn contain_centers_without_distorting() {
        let blit = fit_contain(200, 100, 100, 100).unwrap();
        assert_eq!((blit.dst_w, blit.dst_h), (100, 50));
        assert_eq!((blit.dst_x, blit.dst_y), (0, 25));
        assert_eq!((blit.src_w, blit.src_h), (200, 100));
        assert_eq!(blit.dst_w * 100, blit.dst_h * 200);
    }

    #[test]
    fn rejects_invalid_dimensions() {
        assert!(fit_cover(0, 10, 20, 20).is_none());
        assert!(fit_contain(10, 10, 20, 0).is_none());
    }
}
