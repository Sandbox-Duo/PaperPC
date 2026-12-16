//! Núcleo de renderização do PaperPC, independente de backend e de janelas.
//!
//! A política de visibilidade pertence a `paperpc-core`. Aqui apenas se
//! decide, para cada tick, se um frame é desenhado, limitado ou suspenso, e
//! se mede o resultado. Um adaptador (por exemplo GDI ou, no futuro, `wgpu`)
//! fornece a ação de desenho; este módulo não conhece APIs do Windows.

pub mod bmp;
pub mod frame_loop;
pub mod image;
pub mod jpeg;
pub mod png;
pub mod stats;
pub mod surface;
pub mod uv;

pub use bmp::decode_bmp;
pub use frame_loop::{FrameOutcome, RenderLoop, DEFAULT_REDUCED_INTERVAL};
pub use image::RgbaImage;
pub use jpeg::decode_jpeg;
pub use png::decode_png;
pub use stats::FrameStats;
pub use surface::Surface;
pub use uv::UvTransform;
