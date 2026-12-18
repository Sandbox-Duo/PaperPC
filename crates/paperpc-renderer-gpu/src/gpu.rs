//! Apresentação GPU num `HWND`, com um pipeline WGSL para imagem estática.

use std::ffi::c_void;
use std::num::NonZeroIsize;

use paperpc_renderer::image::RgbaImage;
use paperpc_renderer::UvTransform;
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
};
use wgpu::{
    BindGroup, BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType,
    Buffer, BufferBindingType, Color, ColorTargetState, ColorWrites, CommandEncoderDescriptor,
    Device, DeviceDescriptor, Extent3d, Features, FragmentState, Instance, Limits, LoadOp,
    MemoryHints, MultisampleState, Operations, Origin3d, PipelineLayoutDescriptor, PrimitiveState,
    PrimitiveTopology, Queue, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline,
    RenderPipelineDescriptor, RequestAdapterOptions, Sampler, SamplerBindingType,
    ShaderModuleDescriptor, ShaderSource, ShaderStages, StoreOp, Surface, SurfaceConfiguration,
    SurfaceError, SurfaceTargetUnsafe, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType,
    TextureUsages, TextureViewDescriptor, TextureViewDimension, VertexState,
};

use crate::{FALLBACK_SHADER, WALLPAPER_SHADER};

const UNIFORM_BYTES: u64 = 48;
const BACKGROUND: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const GRADIENT_TOP: [f32; 4] = [0.06, 0.07, 0.10, 1.0];
const GRADIENT_BOTTOM: [f32; 4] = [0.16, 0.18, 0.24, 1.0];

/// Preferências de renderização vindas das opções Lua/UI do wallpaper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RendererPreferences {
    pub low_power: bool,
    pub high_performance: bool,
    pub force_fallback: bool,
    pub nearest_filter: bool,
}

impl Default for RendererPreferences {
    fn default() -> Self {
        Self {
            low_power: false,
            high_performance: true,
            force_fallback: false,
            nearest_filter: false,
        }
    }
}

fn create_pipeline(
    device: &Device,
    shader: &wgpu::ShaderModule,
    layout: &BindGroupLayout,
    format: TextureFormat,
    label: &'static str,
) -> RenderPipeline {
    let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[layout],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&pipeline_layout),
        vertex: VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(ColorTargetState {
                format,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
        }),
        primitive: PrimitiveState {
            topology: PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

/// Renderizador GPU ligado a uma janela Win32.
///
/// O `HWND` tem de permanecer válido enquanto este valor existir. Declarar o
/// `GpuRenderer` depois da janela garante que é destruído primeiro.
pub struct GpuRenderer<'window> {
    surface: Surface<'window>,
    device: Device,
    queue: Queue,
    pipeline: RenderPipeline,
    layout: BindGroupLayout,
    uniform: Buffer,
    sampler: Sampler,
    texture: Option<Texture>,
    texture_size: Option<(u32, u32)>,
    bind_group: Option<BindGroup>,
    effect: u32,
    fallback_pipeline: RenderPipeline,
    fallback_bind_group: BindGroup,
    config: SurfaceConfiguration,
    last_render: Option<(UvTransform, f32)>,
    persistent: Option<Texture>,
}

impl<'window> GpuRenderer<'window> {
    /// Cria a superfície GPU para `hwnd`.
    ///
    /// # Safety
    /// `hwnd` deve ser um `HWND` válido e não nulo que sobreviva ao renderer.
    pub unsafe fn new(hwnd: *mut c_void, width: u32, height: u32) -> Result<Self, String> {
        Self::new_with_preferences(hwnd, width, height, RendererPreferences::default())
    }

    pub unsafe fn new_with_preferences(
        hwnd: *mut c_void,
        width: u32,
        height: u32,
        preferences: RendererPreferences,
    ) -> Result<Self, String> {
        let handle = NonZeroIsize::new(hwnd as isize).ok_or_else(|| "HWND nulo".to_owned())?;
        let instance = Instance::default();
        let target = SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: RawDisplayHandle::Windows(WindowsDisplayHandle::new()),
            raw_window_handle: RawWindowHandle::Win32(Win32WindowHandle::new(handle)),
        };
        let surface = instance
            .create_surface_unsafe(target)
            .map_err(|error| format!("create_surface_unsafe falhou: {error}"))?;

        let power_preference = if preferences.low_power {
            wgpu::PowerPreference::LowPower
        } else if preferences.high_performance {
            wgpu::PowerPreference::HighPerformance
        } else {
            wgpu::PowerPreference::None
        };
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference,
            compatible_surface: Some(&surface),
            force_fallback_adapter: preferences.force_fallback,
        }))
        .map_err(|error| format!("nenhum adaptador GPU disponível: {error}"))?;

        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            label: Some("paperpc-gpu"),
            required_features: Features::empty(),
            required_limits: Limits::default(),
            memory_hints: MemoryHints::default(),
            trace: wgpu::Trace::Off,
        }))
        .map_err(|error| format!("request_device falhou: {error}"))?;

        let mut config = surface
            .get_default_config(&adapter, width.max(1), height.max(1))
            .ok_or_else(|| "superfície incompatível com o adaptador".to_owned())?;
        let capabilities = surface.get_capabilities(&adapter);
        let copy_dst_supported = capabilities.usages.contains(TextureUsages::COPY_DST);
        config.usage = TextureUsages::RENDER_ATTACHMENT
            | if copy_dst_supported {
                TextureUsages::COPY_DST
            } else {
                TextureUsages::empty()
            };
        surface.configure(&device, &config);
        let persistent = copy_dst_supported.then(|| {
            create_persistent_texture(&device, config.width, config.height, config.format)
        });

        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("paperpc-wallpaper.wgsl"),
            source: ShaderSource::Wgsl(WALLPAPER_SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("paperpc-bgl"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline = create_pipeline(
            &device,
            &shader,
            &layout,
            config.format,
            "paperpc-wallpaper",
        );

        let fallback_shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("paperpc-fallback.wgsl"),
            source: ShaderSource::Wgsl(FALLBACK_SHADER.into()),
        });
        let fallback_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("paperpc-fallback-bgl"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let fallback_pipeline = create_pipeline(
            &device,
            &fallback_shader,
            &fallback_layout,
            config.format,
            "paperpc-fallback",
        );
        let fallback_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("paperpc-gradient"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let gradient = [
            GRADIENT_TOP[0],
            GRADIENT_TOP[1],
            GRADIENT_TOP[2],
            GRADIENT_TOP[3],
            GRADIENT_BOTTOM[0],
            GRADIENT_BOTTOM[1],
            GRADIENT_BOTTOM[2],
            GRADIENT_BOTTOM[3],
        ];
        queue.write_buffer(&fallback_buffer, 0, bytemuck::cast_slice(&gradient));
        let fallback_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("paperpc-fallback-bind-group"),
            layout: &fallback_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &fallback_buffer,
                    offset: 0,
                    size: None,
                }),
            }],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("paperpc-uniform"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let filter = if preferences.nearest_filter {
            wgpu::FilterMode::Nearest
        } else {
            wgpu::FilterMode::Linear
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("paperpc-sampler"),
            mag_filter: filter,
            min_filter: filter,
            ..Default::default()
        });

        Ok(Self {
            surface,
            device,
            queue,
            pipeline,
            layout,
            uniform,
            sampler,
            texture: None,
            texture_size: None,
            bind_group: None,
            effect: 0,
            fallback_pipeline,
            fallback_bind_group,
            config,
            last_render: None,
            persistent,
        })
    }

    /// Define o índice do efeito WGSL (ver `paperpc_renderer_gpu::effect_index`).
    pub fn set_effect(&mut self, effect: u32) {
        self.effect = effect;
    }

    /// Formato da superfície escolhido pelo adaptador.
    pub fn format(&self) -> TextureFormat {
        self.config.format
    }

    /// Ajusta a superfície ao novo tamanho da janela.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if self.config.width == width && self.config.height == height {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        if self.persistent.is_some() {
            self.persistent = Some(create_persistent_texture(
                &self.device,
                width,
                height,
                self.config.format,
            ));
        }
        self.last_render = None;
    }

    /// Carrega a imagem para uma textura RGBA8 e cria o `bind_group`.
    pub fn upload(&mut self, image: &RgbaImage) -> Result<(), String> {
        let size = Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        };
        let row_bytes = image.width as usize * 4;
        let padded_row = row_bytes.div_ceil(256) * 256;
        let mut padded = vec![0u8; padded_row * image.height as usize];
        for row in 0..image.height as usize {
            let from = row * row_bytes;
            padded[row * padded_row..row * padded_row + row_bytes]
                .copy_from_slice(&image.pixels[from..from + row_bytes]);
        }
        let layout = TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(padded_row as u32),
            rows_per_image: Some(image.height),
        };

        if self.texture_size == Some((image.width, image.height)) {
            if let Some(texture) = &self.texture {
                self.queue.write_texture(
                    TexelCopyTextureInfo {
                        texture,
                        mip_level: 0,
                        origin: Origin3d::ZERO,
                        aspect: TextureAspect::All,
                    },
                    &padded,
                    layout,
                    size,
                );
                return Ok(());
            }
        }

        let texture = self.device.create_texture(&TextureDescriptor {
            label: Some("paperpc-image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            &padded,
            layout,
            size,
        );

        let view = texture.create_view(&TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("paperpc-bind-group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.uniform,
                        offset: 0,
                        size: None,
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        self.texture_size = Some((image.width, image.height));
        self.texture = Some(texture);
        self.bind_group = Some(bind_group);
        Ok(())
    }

    /// Desenha um frame com a transformação UV escolhida.
    pub fn render(&mut self, transform: UvTransform) -> Result<(), String> {
        self.render_at(transform, 0.0)
    }

    /// Desenha um frame com tempo (segundos) para efeitos animados WGSL.
    pub fn render_at(&mut self, transform: UvTransform, time: f32) -> Result<(), String> {
        let full = [(0, 0, self.config.width.max(1), self.config.height.max(1))];
        self.render_regions(transform, time, &full)
    }

    /// Desenha apenas as regiões visíveis indicadas `(x, y, largura, altura)`
    /// numa textura persistente e copia o resultado para a superfície. As
    /// partes tapadas mantêm o último conteúdo; sem `COPY_DST` na superfície
    /// faz fallback para o desenho completo.
    pub fn render_regions(
        &mut self,
        transform: UvTransform,
        time: f32,
        regions: &[(u32, u32, u32, u32)],
    ) -> Result<(), String> {
        if self.bind_group.is_some() && self.last_render == Some((transform, time)) {
            return Ok(());
        }
        if regions.is_empty() {
            return Ok(());
        }
        let aspect = if self.config.height > 0 {
            self.config.width as f32 / self.config.height as f32
        } else {
            1.0
        };
        let params = [
            transform.scale[0],
            transform.scale[1],
            transform.offset[0],
            transform.offset[1],
            BACKGROUND[0],
            BACKGROUND[1],
            BACKGROUND[2],
            BACKGROUND[3],
            time,
            self.effect as f32,
            aspect,
            0.0,
        ];
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::cast_slice(&params));

        let mut reconfigurations = 0;
        let frame = loop {
            match self.surface.get_current_texture() {
                Ok(frame) => break frame,
                Err(error) => match surface_recovery(&error) {
                    SurfaceRecovery::ReconfigureAndRetry if reconfigurations == 0 => {
                        reconfigurations += 1;
                        self.surface.configure(&self.device, &self.config);
                    }
                    SurfaceRecovery::ReconfigureAndRetry => {
                        return Err(format!(
                            "get_current_texture falhou após reconfigurar a superfície: {error}"
                        ));
                    }
                    SurfaceRecovery::Fail(reason) => {
                        return Err(format!("get_current_texture falhou ({reason}): {error}"));
                    }
                },
            }
        };
        let loaded = self.bind_group.is_some();
        let mut encoder = self
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("paperpc-frame"),
            });
        let (pipeline, bind_group) = match &self.bind_group {
            Some(bind_group) => (&self.pipeline, bind_group),
            None => (&self.fallback_pipeline, &self.fallback_bind_group),
        };
        if let Some(persistent) = &self.persistent {
            let view = persistent.create_view(&TextureViewDescriptor::default());
            {
                let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                    label: Some("paperpc-partial"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: Operations {
                            load: LoadOp::Load,
                            store: StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bind_group, &[]);
                let max_w = self.config.width.max(1);
                let max_h = self.config.height.max(1);
                for &(x, y, w, h) in regions {
                    let x = x.min(max_w - 1);
                    let y = y.min(max_h - 1);
                    let width = w.min(max_w - x).max(1);
                    let height = h.min(max_h - y).max(1);
                    pass.set_scissor_rect(x, y, width, height);
                    pass.draw(0..3, 0..1);
                }
            }
            encoder.copy_texture_to_texture(
                persistent.as_image_copy(),
                frame.texture.as_image_copy(),
                Extent3d {
                    width: self.config.width.max(1),
                    height: self.config.height.max(1),
                    depth_or_array_layers: 1,
                },
            );
        } else {
            let view = frame.texture.create_view(&TextureViewDescriptor::default());
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("paperpc-pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit(Some(encoder.finish()));
        frame.present();
        self.last_render = Some((transform, time));
        if loaded {
            Ok(())
        } else {
            Err("wallpaper não carregado: textura ausente; fallback apresentado".to_owned())
        }
    }
}

fn create_persistent_texture(
    device: &Device,
    width: u32,
    height: u32,
    format: TextureFormat,
) -> Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("paperpc-persistent"),
        size: Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT
            | TextureUsages::COPY_SRC
            | TextureUsages::COPY_DST
            | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SurfaceRecovery {
    ReconfigureAndRetry,
    Fail(&'static str),
}

fn surface_recovery(error: &SurfaceError) -> SurfaceRecovery {
    match error {
        SurfaceError::Lost | SurfaceError::Outdated => SurfaceRecovery::ReconfigureAndRetry,
        SurfaceError::Timeout => SurfaceRecovery::Fail("tempo esgotado"),
        SurfaceError::OutOfMemory => SurfaceRecovery::Fail("memória insuficiente"),
        SurfaceError::Other => SurfaceRecovery::Fail("erro genérico"),
    }
}

#[cfg(test)]
mod tests {
    use paperpc_platform_windows::window::Window;
    use paperpc_renderer::image::RgbaImage;
    use paperpc_renderer::uv::cover;

    use super::*;

    /// Verificação manual do pipeline completo; não é adequada para CI sem GPU.
    #[test]
    #[ignore = "requer adaptador GPU e janela"]
    fn renders_one_frame_through_the_wgsl_pipeline() {
        let window =
            Window::new(64, 48, "PaperPC GPU teste", false).expect("janela oculta deve existir");
        let mut renderer = unsafe { GpuRenderer::new(window.handle(), 64, 48) }
            .expect("adaptador GPU deve estar disponível");
        // Sem textura, o fallback é apresentado mas a chamada falha.
        let error = renderer
            .render(cover(64, 48, 64, 48).unwrap())
            .expect_err("sem textura o frame não pode contar como sucesso");
        assert!(error.contains("não carregado"));
        let image = RgbaImage::new(64, 48, vec![200; 64 * 48 * 4]).expect("imagem de teste válida");
        renderer.upload(&image).expect("textura deve carregar");
        renderer
            .render(cover(64, 48, 64, 48).unwrap())
            .expect("frame deve apresentar sem erro");
    }

    #[test]
    fn surface_recovery_reconfigures_lost_and_outdated_and_reports_failures() {
        assert_eq!(
            surface_recovery(&SurfaceError::Lost),
            SurfaceRecovery::ReconfigureAndRetry
        );
        assert_eq!(
            surface_recovery(&SurfaceError::Outdated),
            SurfaceRecovery::ReconfigureAndRetry
        );
        assert!(matches!(
            surface_recovery(&SurfaceError::Timeout),
            SurfaceRecovery::Fail(_)
        ));
        assert!(matches!(
            surface_recovery(&SurfaceError::OutOfMemory),
            SurfaceRecovery::Fail(_)
        ));
        assert!(matches!(
            surface_recovery(&SurfaceError::Other),
            SurfaceRecovery::Fail(_)
        ));
    }
}
