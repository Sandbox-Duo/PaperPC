//! Backend GPU do PaperPC com `wgpu`.
//!
//! O ciclo, a política de visibilidade e as métricas continuam em
//! `paperpc-renderer`; aqui só existe a apresentação de frames num `HWND`
//! do Windows e o shader WGSL que amostra a imagem.

pub mod gpu;

pub use gpu::GpuRenderer;

/// Shader de apresentação: triângulo que cobre o ecrã e amostra a textura.
///
/// `uv_scale`/`uv_offset` são calculados em `paperpc-renderer::uv`; o fundo é
/// devolvido fora do intervalo da imagem, o que desenha as barras do `Contain`.
pub const WALLPAPER_SHADER: &str = r#"
struct Params {
    uv_scale: vec2<f32>,
    uv_offset: vec2<f32>,
    background: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var image_texture: texture_2d<f32>;
@group(0) @binding(2) var image_sampler: sampler;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOut {
    let corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let corner = corners[index];
    var out: VertexOut;
    out.position = vec4<f32>(corner, 0.0, 1.0);
    out.uv = (corner + vec2<f32>(1.0, 1.0)) * 0.5;
    out.uv.y = 1.0 - out.uv.y;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let uv = in.uv * params.uv_scale + params.uv_offset;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        return params.background;
    }
    return textureSample(image_texture, image_sampler, uv);
}
"#;

/// Shader de fallback: gradiente vertical, usado quando não há textura.
/// Mantém a superfície visível se o carregamento da imagem falhar.
pub const FALLBACK_SHADER: &str = r#"
struct Gradient {
    top: vec4<f32>,
    bottom: vec4<f32>,
};

@group(0) @binding(0) var<uniform> gradient: Gradient;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOut {
    let corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let corner = corners[index];
    var out: VertexOut;
    out.position = vec4<f32>(corner, 0.0, 1.0);
    out.uv = (corner + vec2<f32>(1.0, 1.0)) * 0.5;
    out.uv.y = 1.0 - out.uv.y;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    return mix(gradient.top, gradient.bottom, in.uv.y);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_declares_both_entry_points_and_bindings() {
        assert!(WALLPAPER_SHADER.contains("@vertex\nfn vs_main"));
        assert!(WALLPAPER_SHADER.contains("@fragment\nfn fs_main"));
        assert!(WALLPAPER_SHADER.contains("@group(0) @binding(0) var<uniform>"));
        assert!(WALLPAPER_SHADER.contains("textureSample"));
    }

    #[test]
    fn fallback_shader_has_its_own_gradient_uniform() {
        assert!(FALLBACK_SHADER.contains("@vertex\nfn vs_main"));
        assert!(FALLBACK_SHADER.contains("@fragment\nfn fs_main"));
        assert!(FALLBACK_SHADER.contains("var<uniform> gradient"));
        assert!(FALLBACK_SHADER.contains("mix(gradient.top, gradient.bottom"));
    }
}
