//! Backend GPU do PaperPC com `wgpu`.
//!
//! O ciclo, a política de visibilidade e as métricas continuam em
//! `paperpc-renderer`; aqui só existe a apresentação de frames num `HWND`
//! do Windows e os shaders WGSL próprios do PaperPC.

pub mod gpu;

pub use gpu::{GpuRenderer, RendererPreferences};

/// Número de variações de efeitos WGSL próprios disponíveis.
pub const EFFECT_COUNT: u32 = 20;

/// Converte o nome Lua/UI de um efeito no índice usado pelo shader.
pub fn effect_index(name: &str) -> u32 {
    match name {
        "aurora" => 1,
        "plasma" => 2,
        "wave" => 3,
        "ripple" => 4,
        "kaleidoscope" => 5,
        "crt" => 6,
        "noir" => 7,
        "neon" => 8,
        "pixelate" => 9,
        "vignette" => 10,
        "mirror" => 11,
        "chroma" => 12,
        "drift" => 13,
        "zoom" => 14,
        "twilight" => 15,
        "vhs" => 16,
        "holo" => 17,
        "dream" => 18,
        "frost" => 19,
        _ => 0,
    }
}

/// Shader de apresentação: triângulo que cobre o ecrã, amostra a textura e
/// aplica uma de várias variações WGSL próprias (20 modos, incluindo `none`).
///
/// `uv_scale`/`uv_offset` são calculados em `paperpc-renderer::uv` (ou
/// equivalentes para `Stretch`/`Center`/`Span`); o fundo é devolvido fora do
/// intervalo da imagem, o que desenha as barras do `Fix`/`Center`.
pub const WALLPAPER_SHADER: &str = r#"
struct Params {
    uv_scale: vec2<f32>,
    uv_offset: vec2<f32>,
    background: vec4<f32>,
    time: f32,
    effect: f32,
    aspect: f32,
    _pad: f32,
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

fn sample_image(uv: vec2<f32>) -> vec4<f32> {
    let clamped = clamp(uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    return textureSampleLevel(image_texture, image_sampler, clamped, 0.0);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn hsv_shift(c: vec3<f32>, shift: f32, saturation: f32, value: f32) -> vec3<f32> {
    let l = luma(c);
    let sat = mix(vec3<f32>(l, l, l), c, saturation);
    let tint = vec3<f32>(
        0.5 + 0.5 * sin(shift * 6.28318),
        0.5 + 0.5 * sin((shift + 0.33) * 6.28318),
        0.5 + 0.5 * sin((shift + 0.66) * 6.28318),
    );
    return clamp(mix(sat, sat * (0.68 + tint * 0.65), 0.5) * value, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    var uv = in.uv * params.uv_scale + params.uv_offset;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        return params.background;
    }
    let id = i32(params.effect + 0.5);
    let t = params.time;
    let aspect = params.aspect;
    var p = uv;

    if (id == 3) {
        p.x += sin(uv.y * 16.0 + t * 1.3) * 0.012;
        p.y += cos(uv.x * 12.0 + t * 0.9) * 0.008;
    } else if (id == 4) {
        let d = uv - vec2<f32>(0.5, 0.5);
        let dist = length(d);
        let amt = sin(dist * 42.0 - t * 3.0) * 0.012 * smoothstep(0.55, 0.0, dist);
        p = uv + normalize(d + vec2<f32>(0.0001, 0.0)) * amt;
    } else if (id == 5) {
        let d = (uv - vec2<f32>(0.5)) * vec2<f32>(aspect, 1.0);
        let angle = atan2(d.y, d.x);
        let r = length(d);
        let seg = 3.14159265 / 4.0;
        let folded = abs((angle % (seg * 2.0)) - seg);
        p = vec2<f32>(cos(folded) * r / max(aspect, 0.1), sin(folded) * r) + vec2<f32>(0.5);
        p = p + vec2<f32>(sin(t * 0.4) * 0.02, 0.0);
    } else if (id == 9) {
        let cells = vec2<f32>(160.0, 90.0);
        p = (floor(uv * cells) + vec2<f32>(0.5)) / cells;
    } else if (id == 11) {
        p.x = 1.0 - abs(uv.x * 2.0 - 1.0);
    } else if (id == 14) {
        let d = uv - vec2<f32>(0.5);
        p = vec2<f32>(0.5) + d * (1.0 + sin(t * 0.5) * 0.035);
    } else if (id == 13) {
        p = uv + vec2<f32>(sin(t * 0.25) * 0.014, cos(t * 0.2) * 0.01);
    } else if (id == 16) {
        let line = floor(uv.y * 180.0);
        let jitter = sin(line * 12.3 + t * 2.0) * 0.0018;
        p.x = uv.x + jitter;
    } else if (id == 17) {
        p = uv + vec2<f32>(sin(uv.y * 7.0 + t) * 0.003, cos(uv.x * 5.0 + t * 0.7) * 0.003);
    }

    var c = sample_image(p);

    if (id == 1) {
        let g = vec3<f32>(
            0.18 + 0.22 * sin(uv.x * 4.0 + t * 0.7),
            0.24 + 0.22 * sin(uv.y * 3.0 + t * 0.55 + 1.2),
            0.30 + 0.20 * sin((uv.x + uv.y) * 4.0 + t * 0.4 + 2.1),
        );
        let band = smoothstep(0.2, 0.9, 0.5 + 0.5 * sin(uv.y * 9.0 + sin(uv.x * 3.0 + t * 0.4) * 1.6));
        c = vec4<f32>(mix(c.rgb, c.rgb + g * (0.55 + band * 0.8), 0.62), c.a);
    } else if (id == 2) {
        let v = sin(uv.x * 12.0 + t) + sin(uv.y * 10.0 - t * 1.2) + sin((uv.x + uv.y) * 9.0 + t * 0.6);
        let glow = 0.5 + 0.5 * sin(v * 1.7);
        let tint = vec3<f32>(0.55 + 0.45 * sin(v + t * 0.3), 0.4 + 0.35 * sin(v + 2.0), 0.55 + 0.4 * sin(v + 4.0));
        c = vec4<f32>(mix(c.rgb, c.rgb * (0.75 + tint * 0.65) + tint * glow * 0.16, 0.75), c.a);
    } else if (id == 3) {
        c = vec4<f32>(c.rgb * vec3<f32>(0.94, 0.99, 1.06) + vec3<f32>(0.0, 0.015, 0.03), c.a);
    } else if (id == 4) {
        let d = length(uv - vec2<f32>(0.5, 0.52));
        c = vec4<f32>(c.rgb * (0.82 + 0.25 * sin(d * 30.0 - t * 2.0)), c.a);
    } else if (id == 5) {
        c = vec4<f32>(hsv_shift(c.rgb, 0.03 * sin(t * 0.3), 1.2, 1.08), c.a);
    } else if (id == 6) {
        let scan = 0.86 + 0.14 * sin(uv.y * 320.0 * 3.14159);
        let r = sample_image(p + vec2<f32>(0.0015, 0.0)).r;
        let b = sample_image(p - vec2<f32>(0.0015, 0.0)).b;
        let flicker = 0.96 + 0.04 * sin(t * 37.0);
        c = vec4<f32>(vec3<f32>(r, c.g, b) * scan * vec3<f32>(0.9, 1.0, 1.04) * flicker, c.a);
    } else if (id == 7) {
        let gray = luma(c.rgb);
        let contrast = clamp((gray - 0.5) * 1.25 + 0.5, 0.0, 1.0);
        c = vec4<f32>(vec3<f32>(contrast) * vec3<f32>(0.98, 0.985, 1.0), c.a);
    } else if (id == 8) {
        let glow = smoothstep(0.35, 0.95, luma(c.rgb));
        let neon = mix(vec3<f32>(0.12, 0.72, 1.0), vec3<f32>(1.0, 0.24, 0.72), uv.x * 0.6 + 0.2 * sin(t * 0.5));
        c = vec4<f32>(c.rgb * 0.78 + neon * glow * 0.65, c.a);
    } else if (id == 9) {
        c = vec4<f32>(floor(c.rgb * 10.0 + 0.5) / 10.0, c.a);
    } else if (id == 10) {
        let d = length((uv - vec2<f32>(0.5)) * vec2<f32>(1.1, 1.0));
        let vig = smoothstep(0.78, 0.25, d);
        c = vec4<f32>(c.rgb * (0.68 + 0.32 * vig), c.a);
    } else if (id == 11) {
        c = vec4<f32>(mix(c.rgb, c.bgr, 0.18 * smoothstep(0.2, 0.9, abs(uv.x - 0.5) * 2.0)), c.a);
    } else if (id == 12) {
        let r = sample_image(p + vec2<f32>(0.004, 0.0)).r;
        let b = sample_image(p - vec2<f32>(0.004, 0.0)).b;
        c = vec4<f32>(r, c.g, b, c.a);
    } else if (id == 13) {
        let warm = vec3<f32>(1.05, 0.98, 0.9);
        c = vec4<f32>(mix(c.rgb, c.rgb * warm, 0.6), c.a);
    } else if (id == 14) {
        let edge = smoothstep(0.62, 0.98, length((uv - vec2<f32>(0.5)) * vec2<f32>(1.1, 1.0)));
        c = vec4<f32>(c.rgb * (1.0 + sin(t * 0.7) * 0.04) + vec3<f32>(0.03, 0.03, 0.05) * edge, c.a);
    } else if (id == 15) {
        let tint = mix(vec3<f32>(0.55, 0.42, 0.85), vec3<f32>(1.0, 0.68, 0.45), clamp(uv.y * 0.8 + 0.1 * sin(t * 0.3), 0.0, 1.0));
        c = vec4<f32>(mix(c.rgb, c.rgb * tint + tint * 0.08, 0.58), c.a);
    } else if (id == 16) {
        let scan = 0.86 + 0.14 * sin(uv.y * 600.0);
        let noise = fract(sin(dot(uv * 1000.0 + t * 7.0, vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5;
        let r = sample_image(p + vec2<f32>(0.003, 0.0)).r;
        let b = sample_image(p - vec2<f32>(0.003, 0.0)).b;
        c = vec4<f32>(vec3<f32>(r, c.g, b) * scan + noise * 0.06, c.a);
    } else if (id == 17) {
        let sheen = 0.5 + 0.5 * sin(uv.x * 9.0 + uv.y * 5.0 + t * 1.2);
        let rainbow = hsv_shift(vec3<f32>(sheen, sheen, sheen), fract(uv.x * 0.35 + uv.y * 0.2 + t * 0.04) + 0.05, 0.75, 1.0);
        c = vec4<f32>(c.rgb * 0.86 + rainbow * 0.2 * (0.4 + 0.6 * sheen), c.a);
    } else if (id == 18) {
        let soft = (sample_image(p + vec2<f32>(0.006, 0.0)) + sample_image(p - vec2<f32>(0.006, 0.0)) + sample_image(p + vec2<f32>(0.0, 0.006)) + sample_image(p - vec2<f32>(0.0, 0.006))) * 0.25;
        let bright = max(c.rgb, soft.rgb);
        c = vec4<f32>(mix(c.rgb, bright, 0.55), c.a);
        c = vec4<f32>(c.rgb * vec3<f32>(1.04, 0.99, 1.02) + vec3<f32>(0.02, 0.01, 0.03), c.a);
    } else if (id == 19) {
        let crystal = sin(uv.x * 75.0 + sin(uv.y * 18.0) * 2.0) * sin(uv.y * 60.0 + t * 0.6);
        let tint = vec3<f32>(0.78, 0.92, 1.08);
        c = vec4<f32>(mix(c.rgb, c.rgb * tint, 0.42) + vec3<f32>(0.035, 0.055, 0.085) * crystal, c.a);
    }
    return vec4<f32>(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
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
        assert!(WALLPAPER_SHADER.contains("textureSampleLevel"));
    }

    #[test]
    fn fallback_shader_has_its_own_gradient_uniform() {
        assert!(FALLBACK_SHADER.contains("@vertex\nfn vs_main"));
        assert!(FALLBACK_SHADER.contains("@fragment\nfn fs_main"));
        assert!(FALLBACK_SHADER.contains("var<uniform> gradient"));
        assert!(FALLBACK_SHADER.contains("mix(gradient.top, gradient.bottom"));
    }

    #[test]
    fn built_in_wgsl_shaders_validate() {
        for shader in [WALLPAPER_SHADER, FALLBACK_SHADER] {
            let module = naga::front::wgsl::parse_str(shader).expect("WGSL deve fazer parse");
            let mut validator = naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            );
            validator
                .validate(&module)
                .expect("WGSL deve validar sem erros");
        }
    }

    #[test]
    fn effect_names_map_to_shader_indices() {
        assert_eq!(effect_index("none"), 0);
        assert_eq!(effect_index("aurora"), 1);
        assert_eq!(effect_index("frost"), EFFECT_COUNT - 1);
        assert_eq!(effect_index("unknown"), 0);
        let names = [
            "none",
            "aurora",
            "plasma",
            "wave",
            "ripple",
            "kaleidoscope",
            "crt",
            "noir",
            "neon",
            "pixelate",
            "vignette",
            "mirror",
            "chroma",
            "drift",
            "zoom",
            "twilight",
            "vhs",
            "holo",
            "dream",
            "frost",
        ];
        assert_eq!(names.len() as u32, EFFECT_COUNT);
        for (index, name) in names.iter().enumerate() {
            assert_eq!(effect_index(name), index as u32, "efeito {name}");
        }
    }
}
