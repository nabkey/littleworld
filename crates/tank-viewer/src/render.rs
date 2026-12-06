//! The wgpu renderer: painted map, abundance marks, and SDF sprites.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::paint::Painted;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct Globals {
    pub screen: [f32; 4],
    pub camera: [f32; 4],
    pub map: [f32; 4],
    pub bands: [f32; 4],
    pub grade_r: [f32; 4],
    pub grade_g: [f32; 4],
    pub grade_b: [f32; 4],
    /// Territory morph (0..1), show territories, show borders, looking back.
    pub overlay: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Mark {
    pub pos: [f32; 2],
    pub kind: u32,
    pub threshold: f32,
    pub seed: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct Sprite {
    pub pos: [f32; 2],
    pub pos2: [f32; 2],
    pub size: f32,
    pub min_px: f32,
    pub kind: u32,
    pub _pad: u32,
    pub colour: [f32; 4],
    pub param: [f32; 4],
}

pub mod kind {
    pub const FIGURE: u32 = 0;
    pub const DOT: u32 = 1;
    pub const SPLAT: u32 = 2;
    pub const GATHER: u32 = 3;
    pub const GIVE: u32 = 4;
    pub const STRIKE: u32 = 5;
    pub const SIGNAL: u32 = 6;
    pub const BLOOM: u32 = 7;
    pub const DEATH: u32 = 8;
    pub const SCAR: u32 = 9;
    pub const RING: u32 = 10;
    pub const HALO: u32 = 11;
    pub const ROUTE: u32 = 12;
    pub const HATCH: u32 = 13;
}

struct MapResources {
    bind: wgpu::BindGroup,
    land: wgpu::TextureView,
    ink: wgpu::TextureView,
    stock_view: wgpu::TextureView,
    terr: [wgpu::TextureView; 4],
    fields: wgpu::TextureView,
    stock: wgpu::Texture,
    map_w: u32,
    map_h: u32,
    marks: wgpu::Buffer,
    mark_count: u32,
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    layout: wgpu::BindGroupLayout,
    map_pipe: wgpu::RenderPipeline,
    mark_pipe: wgpu::RenderPipeline,
    sprite_pipe: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    sampler: wgpu::Sampler,
    sprites: wgpu::Buffer,
    sprite_cap: usize,
    res: Option<MapResources>,
    pub backend: String,
}

const SHADER: &str = include_str!("shaders.wgsl");

/// GPU errors reported by wgpu, collected for the UI to show.
pub static ERRORS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn report(msg: String) {
    web_sys::console::error_1(&msg.clone().into());
    if let Ok(mut e) = ERRORS.lock() {
        e.push(msg);
    }
}

impl Renderer {
    pub async fn new(canvas: web_sys::HtmlCanvasElement) -> Result<Renderer, String> {
        let (w, h) = (canvas.width().max(1), canvas.height().max(1));
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        // `?gl` in the URL forces the WebGL2 path (for checking the fallback).
        let force_gl = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .is_some_and(|q| q.contains("gl"));
        desc.backends = if force_gl {
            wgpu::Backends::GL
        } else {
            wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL
        };
        let instance = wgpu::util::new_instance_with_webgpu_detection(desc).await;
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|e| format!("surface: {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| format!("adapter: {e}"))?;
        let info = adapter.get_info();
        let backend = match info.backend {
            wgpu::Backend::BrowserWebGpu => "WebGPU".to_string(),
            wgpu::Backend::Gl => "WebGL2".to_string(),
            b => format!("{b:?}"),
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("atlas"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("device: {e}"))?;
        device.on_uncaptured_error(std::sync::Arc::new(|e: wgpu::Error| {
            report(format!("GPU error: {e}"))
        }));
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let mut config = surface
            .get_default_config(&adapter, w, h)
            .ok_or("surface not supported")?;
        config.format = format;
        config.view_formats = vec![];
        config.alpha_mode = caps.alpha_modes[0];
        surface.configure(&device, &config);

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex_entry(1, true),
                tex_entry(2, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex_entry(4, false),
                tex_entry(5, true),
                tex_entry(6, true),
                tex_entry(7, true),
                tex_entry(8, true),
                tex_entry(9, true),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("atlas"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("atlas"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let premul = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        let target = |blend| {
            [Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })]
        };
        let map_targets = target(None);
        let map_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("map"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_map"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_map"),
                compilation_options: Default::default(),
                targets: &map_targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        let mark_attrs =
            wgpu::vertex_attr_array![0 => Float32x2, 1 => Uint32, 2 => Float32, 3 => Float32];
        let blend_targets = target(Some(premul));
        let mark_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("marks"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_mark"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Mark>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &mark_attrs,
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_mark"),
                compilation_options: Default::default(),
                targets: &blend_targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        let sprite_attrs = wgpu::vertex_attr_array![
            0 => Float32x2, 1 => Float32x2, 2 => Float32, 3 => Float32, 4 => Uint32,
            5 => Float32x4, 6 => Float32x4
        ];
        // Attribute 5 starts after the padding word.
        let mut sprite_attrs = sprite_attrs;
        sprite_attrs[5].offset = 32;
        sprite_attrs[6].offset = 48;
        let sprite_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sprites"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_sprite"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Sprite>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &sprite_attrs,
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_sprite"),
                compilation_options: Default::default(),
                targets: &blend_targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let sprite_cap = 4096;
        let sprites = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprites"),
            size: (sprite_cap * std::mem::size_of::<Sprite>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Renderer {
            surface,
            device,
            queue,
            config,
            layout,
            map_pipe,
            mark_pipe,
            sprite_pipe,
            globals,
            sampler,
            sprites,
            sprite_cap,
            res: None,
            backend,
        })
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        let (w, h) = (w.max(1), h.max(1));
        let max = self.device.limits().max_texture_dimension_2d;
        let (w, h) = (w.min(max), h.min(max));
        if (w, h) != (self.config.width, self.config.height) {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.device, &self.config);
        }
    }

    pub fn has_map(&self) -> bool {
        self.res.is_some()
    }

    /// Upload the painted map and build the static abundance marks.
    pub fn set_map(&mut self, painted: &Painted, map_w: u32, map_h: u32, marks: &[Mark]) {
        let land = self.texture(
            painted.width,
            painted.height,
            wgpu::TextureFormat::Rgba8Unorm,
            &painted.land,
            4,
        );
        let ink = self.texture(
            painted.width,
            painted.height,
            wgpu::TextureFormat::Rgba8Unorm,
            &painted.ink,
            4,
        );
        let stock = self.texture(
            map_w,
            map_h,
            wgpu::TextureFormat::R8Unorm,
            &vec![255u8; (map_w * map_h) as usize],
            1,
        );
        let lv = land.create_view(&Default::default());
        let iv = ink.create_view(&Default::default());
        let sv = stock.create_view(&Default::default());
        let blank = || {
            self.texture(1, 1, wgpu::TextureFormat::Rgba8Unorm, &[0, 0, 0, 0], 4)
                .create_view(&Default::default())
        };
        let terr = [blank(), blank(), blank(), blank()];
        let fields = blank();
        let bind = self.bind_group(&lv, &iv, &sv, &terr, &fields);
        let empty = [Mark::zeroed()];
        let marks_buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("marks"),
                contents: if marks.is_empty() {
                    bytemuck::cast_slice(&empty)
                } else {
                    bytemuck::cast_slice(marks)
                },
                usage: wgpu::BufferUsages::VERTEX,
            });
        self.res = Some(MapResources {
            bind,
            land: lv,
            ink: iv,
            stock_view: sv,
            terr,
            fields,
            stock,
            map_w,
            map_h,
            marks: marks_buf,
            mark_count: marks.len() as u32,
        });
    }

    fn bind_group(
        &self,
        land: &wgpu::TextureView,
        ink: &wgpu::TextureView,
        stock: &wgpu::TextureView,
        terr: &[wgpu::TextureView; 4],
        fields: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        fn tv(b: u32, v: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry {
                binding: b,
                resource: wgpu::BindingResource::TextureView(v),
            }
        }
        let entries = [
            wgpu::BindGroupEntry {
                binding: 0,
                resource: self.globals.as_entire_binding(),
            },
            tv(1, land),
            tv(2, ink),
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            },
            tv(4, stock),
            tv(5, &terr[0]),
            tv(6, &terr[1]),
            tv(7, &terr[2]),
            tv(8, &terr[3]),
            tv(9, fields),
        ];
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &self.layout,
            entries: &entries,
        })
    }

    /// Show new territories; the previous ones become the morph's starting point.
    pub fn set_territory(&mut self, t: &crate::atlas::TerritoryTex) {
        let color = self
            .texture(t.w, t.h, wgpu::TextureFormat::Rgba8Unorm, &t.color, 4)
            .create_view(&Default::default());
        let aux = self
            .texture(t.w, t.h, wgpu::TextureFormat::Rgba8Unorm, &t.aux, 4)
            .create_view(&Default::default());
        let Some(r) = self.res.as_mut() else { return };
        let was_c = r.terr[0].clone();
        let was_a = r.terr[1].clone();
        r.terr = [color, aux, was_c, was_a];
        let (land, ink, stock) = (r.land.clone(), r.ink.clone(), r.stock_view.clone());
        let terr = r.terr.clone();
        let fields = r.fields.clone();
        let bind = self.bind_group(&land, &ink, &stock, &terr, &fields);
        if let Some(r) = self.res.as_mut() {
            r.bind = bind;
        }
    }

    /// Upload composited landscape field overlay RGBA texture (sound, aroma, paths, death, shelter).
    pub fn set_fields(&mut self, w: u32, h: u32, rgba: &[u8]) {
        let view = self
            .texture(w, h, wgpu::TextureFormat::Rgba8Unorm, rgba, 4)
            .create_view(&Default::default());
        let Some(r) = self.res.as_mut() else { return };
        r.fields = view;
        let (land, ink, stock) = (r.land.clone(), r.ink.clone(), r.stock_view.clone());
        let terr = r.terr.clone();
        let fields = r.fields.clone();
        let bind = self.bind_group(&land, &ink, &stock, &terr, &fields);
        if let Some(r) = self.res.as_mut() {
            r.bind = bind;
        }
    }

    fn texture(
        &self,
        w: u32,
        h: u32,
        format: wgpu::TextureFormat,
        data: &[u8],
        bpp: u32,
    ) -> wgpu::Texture {
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.write(&tex, w, h, data, bpp);
        tex
    }

    fn write(&self, tex: &wgpu::Texture, w: u32, h: u32, data: &[u8], bpp: u32) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * bpp),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }

    pub fn update_stock(&self, stock: &[u8]) {
        if let Some(r) = &self.res
            && stock.len() == (r.map_w * r.map_h) as usize
        {
            self.write(&r.stock, r.map_w, r.map_h, stock, 1);
        }
    }

    pub fn draw(&mut self, globals: &Globals, sprites: &[Sprite]) {
        let Some(res) = &self.res else { return };
        if sprites.len() > self.sprite_cap {
            self.sprite_cap = sprites.len().next_power_of_two();
            self.sprites = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sprites"),
                size: (self.sprite_cap * std::mem::size_of::<Sprite>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        self.queue
            .write_buffer(&self.globals, 0, bytemuck::bytes_of(globals));
        if !sprites.is_empty() {
            self.queue
                .write_buffer(&self.sprites, 0, bytemuck::cast_slice(sprites));
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            _ => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("atlas"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.949,
                            g: 0.918,
                            b: 0.847,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &res.bind, &[]);
            pass.set_pipeline(&self.map_pipe);
            pass.draw(0..3, 0..1);
            if globals.map[2] > 0.01 && res.mark_count > 0 {
                pass.set_pipeline(&self.mark_pipe);
                pass.set_vertex_buffer(0, res.marks.slice(..));
                pass.draw(0..6, 0..res.mark_count);
            }
            if !sprites.is_empty() {
                pass.set_pipeline(&self.sprite_pipe);
                pass.set_vertex_buffer(0, self.sprites.slice(..));
                pass.draw(0..6, 0..sprites.len() as u32);
            }
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(frame);
    }
}

fn tex_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: if filterable {
            wgpu::ShaderStages::FRAGMENT
        } else {
            wgpu::ShaderStages::VERTEX
        },
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// Static abundance marks: a few per resource tile, each with its own threshold.
pub fn build_marks(world: &tank_proto::StaticWorld) -> Vec<Mark> {
    let w = world.width as usize;
    let mut out = Vec::new();
    for (i, &k) in world.terrain.iter().enumerate() {
        if world.is_river(i) {
            continue;
        }
        let (x, y) = ((i % w) as f32, (i / w) as f32);
        let (kind, n) = match k {
            2 => (0u32, 2),
            3 => (1u32, 2),
            4 => (2u32, 1),
            _ => continue,
        };
        for j in 0..n {
            let h = hash(i as u32 * 7 + j);
            let jx = ((h & 0xff) as f32 / 255.0) * 0.6 + 0.2;
            let jy = (((h >> 8) & 0xff) as f32 / 255.0) * 0.6 + 0.2;
            out.push(Mark {
                pos: [x + jx, y + jy],
                kind,
                threshold: (j as f32 + 0.5) / n as f32,
                seed: ((h >> 16) & 0xff) as f32 / 255.0,
            });
        }
    }
    out
}

fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}
