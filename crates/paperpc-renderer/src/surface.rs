//! Superfície de renderização abstrata: dimensões lógicas da área desenhável.

/// Área onde o adaptador desenha. Não possui recursos nativos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    width: u32,
    height: u32,
}

impl Surface {
    /// Cria uma superfície; dimensões zero não são válidas.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        Some(Self { width, height })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn area(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// Ajusta a superfície ao novo tamanho. Dimensões inválidas são ignoradas.
    pub fn resize(&mut self, width: u32, height: u32) -> bool {
        if width == 0 || height == 0 {
            return false;
        }
        self.width = width;
        self.height = height;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_surface() {
        assert!(Surface::new(0, 10).is_none());
        assert!(Surface::new(10, 0).is_none());
    }

    #[test]
    fn resize_keeps_previous_size_on_invalid_input() {
        let mut surface = Surface::new(100, 50).unwrap();
        assert_eq!((surface.width(), surface.height()), (100, 50));
        assert_eq!(surface.area(), 5_000);
        assert!(!surface.resize(0, 20));
        assert_eq!((surface.width(), surface.height()), (100, 50));
        assert!(surface.resize(640, 360));
        assert_eq!(surface.area(), 230_400);
    }
}
