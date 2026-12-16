//! `DrawCommand` の列を、重ね順のままインスタンス描画する。
//!
//! 1 インスタンスは命令 64 バイトそのもの。コスチュームはテクスチャ配列に詰め、
//! 1 フレームで入り切らないときだけ draw call を分ける。

mod atlas;
mod geom;
mod raster;

use std::sync::Arc;

use atlas::{Atlas, AtlasItem, Demand, UploadCtx};
use ez_core::{DrawCommand, DrawKind};
use wgpu::util::DeviceExt;

/// PNG / JPEG / SVG。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostumeFormat {
    Svg,
    Png,
    Jpeg,
}

/// `set_costumes` に渡す 1 枚。添字が `DrawCommand::costume`。
/// 寸法は [`ez_core::Costume`] と同じで、ステージ座標。
#[derive(Clone, Debug)]
pub struct CostumeSource {
    pub bytes: Arc<[u8]>,
    pub format: CostumeFormat,
    pub center: [f32; 2],
    pub size: [f32; 2],
}

/// 1 フレームで受け取った命令と、アトラスの使い方。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    pub received: u32,
    pub discarded: u32,
    pub draw_calls: u32,
    /// アトラスに置いてあるテクセル数。
    pub atlas_texels: u64,
    /// 確保してあるテクセル数。
    pub atlas_capacity: u64,
}

/// `render_to_rgba` が返す画像。上の行から、乗算済みの RGBA8。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameRgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FrameUniform {
    viewport: [f32; 2],
    pixel: [f32; 2],
}

struct Batch {
    group: usize,
    start: u32,
    count: u32,
}

const SHADER: &str = include_str!("shader.wgsl");

/// ステージの命令を wgpu で描く。`device` と `queue` は呼び出しのたびに受け取る。
pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    storage: wgpu::Buffer,
    storage_cap: u64,
    storage_epoch: u64,
    quad: wgpu::Buffer,
    indices: wgpu::Buffer,
    instances: wgpu::Buffer,
    instance_cap: u64,
    atlas: Atlas,
    costumes: Vec<CostumeSource>,
    preload: Vec<u32>,
    needed: Vec<(u32, i16)>,
    kept: Vec<DrawCommand>,
    drawn: Vec<DrawCommand>,
    batches: Vec<Batch>,
    stats: RenderStats,
}

impl Renderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ez-render/shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ez-render/layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ez-render/pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ez-render/pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 8,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        }],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x4,
                                offset: 0,
                                shader_location: 1,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x4,
                                offset: 16,
                                shader_location: 2,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x4,
                                offset: 32,
                                shader_location: 3,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Uint32x4,
                                offset: 48,
                                shader_location: 4,
                            },
                        ],
                    }),
                ],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ez-render/sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ez-render/uniform"),
            size: 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let storage_cap = 256 * std::mem::size_of::<AtlasItem>() as u64;
        let storage = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ez-render/items"),
            size: storage_cap,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let quad = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ez-render/quad"),
            contents: bytemuck::cast_slice(&[[0.0f32, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices: [u16; 6] = [0, 1, 2, 2, 1, 3];
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ez-render/indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let instance_cap = 256 * 64;
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ez-render/instances"),
            size: instance_cap,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let epoch = 1;
        let atlas = Atlas::new(&UploadCtx {
            device,
            queue,
            layout: &layout,
            uniform: &uniform,
            storage: &storage,
            sampler: &sampler,
            epoch,
        });
        Self {
            pipeline,
            layout,
            sampler,
            uniform,
            storage,
            storage_cap,
            storage_epoch: epoch,
            quad,
            indices: index_buf,
            instances,
            instance_cap,
            atlas,
            costumes: Vec::new(),
            preload: Vec::new(),
            needed: Vec::new(),
            kept: Vec::new(),
            drawn: Vec::new(),
            batches: Vec::new(),
            stats: RenderStats::default(),
        }
    }

    pub fn set_costumes(&mut self, costumes: Vec<CostumeSource>) {
        self.costumes = costumes;
        self.atlas.invalidate();
    }

    /// 次の `prepare` で、空きがあれば先に載せる素材。
    pub fn preload(&mut self, indices: &[u32]) {
        self.preload.clear();
        self.preload.extend_from_slice(indices);
    }

    pub fn stats(&self) -> RenderStats {
        self.stats
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        viewport_px: [u32; 2],
        commands: &[DrawCommand],
    ) {
        encoder.insert_debug_marker("ez-render");
        let viewport = [viewport_px[0].max(1), viewport_px[1].max(1)];
        self.stats.received = commands.len() as u32;
        self.needed.clear();
        self.kept.clear();
        for cmd in commands {
            let fitted = self.geom_of(cmd);
            if geom::discard(cmd, fitted, viewport) {
                continue;
            }
            if textured(cmd) {
                let src = &self.costumes[cmd.costume as usize];
                note_mip(
                    &mut self.needed,
                    cmd.costume,
                    desired_mip(src, cmd.a[2], viewport),
                );
            }
            self.kept.push(*cmd);
        }

        self.ensure_storage(device, self.costumes.len().max(1));
        let mut demands = Vec::with_capacity(self.needed.len() + self.preload.len());
        for &(costume, mip) in &self.needed {
            demands.push(Demand {
                costume,
                mip,
                preload: false,
            });
        }
        for &costume in &self.preload {
            if costume as usize >= self.costumes.len() {
                continue;
            }
            if self.needed.iter().any(|(id, _)| *id == costume) {
                continue;
            }
            let src = &self.costumes[costume as usize];
            demands.push(Demand {
                costume,
                mip: desired_mip(src, 100.0, viewport),
                preload: true,
            });
        }

        let max_dim = self.atlas.size();
        let epoch = self.storage_epoch;
        let mut atlas = std::mem::take(&mut self.atlas);
        {
            let costumes = &self.costumes;
            let ctx = UploadCtx {
                device,
                queue,
                layout: &self.layout,
                uniform: &self.uniform,
                storage: &self.storage,
                sampler: &self.sampler,
                epoch,
            };
            atlas.sync(&ctx, &demands, |costume, mip| {
                let src = costumes.get(costume as usize)?;
                let (svg_w, svg_h) = svg_pixels(src, mip, max_dim);
                raster::decode(src, max_dim, svg_w, svg_h).ok()
            });
        }
        self.atlas = atlas;

        let items = self.items();
        if !items.is_empty() {
            queue.write_buffer(&self.storage, 0, bytemuck::cast_slice(&items));
        }
        let pixel = geom::pixel_stage(viewport);
        let frame = FrameUniform {
            viewport: [viewport[0] as f32, viewport[1] as f32],
            pixel,
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&frame));

        self.drawn.clear();
        self.batches.clear();
        let kept = std::mem::take(&mut self.kept);
        let mut open: Option<(usize, u32)> = None;
        for cmd in &kept {
            let Some(group) = self.group_of(cmd, open.map(|(group, _)| group)) else {
                continue;
            };
            if let Some((current, start)) = open {
                if current != group {
                    let end = self.drawn.len() as u32;
                    if end > start {
                        self.batches.push(Batch {
                            group: current,
                            start,
                            count: end - start,
                        });
                    }
                    open = Some((group, end));
                }
            } else {
                open = Some((group, self.drawn.len() as u32));
            }
            self.drawn.push(*cmd);
        }
        if let Some((group, start)) = open {
            let end = self.drawn.len() as u32;
            if end > start {
                self.batches.push(Batch {
                    group,
                    start,
                    count: end - start,
                });
            }
        }
        self.kept = kept;
        self.kept.clear();

        self.ensure_instances(device, self.drawn.len());
        if !self.drawn.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.drawn));
        }
        self.stats.discarded = self.stats.received - self.drawn.len() as u32;
        self.stats.draw_calls = self.batches.len() as u32;
        let (used, capacity) = self.atlas.texels();
        self.stats.atlas_texels = used;
        self.stats.atlas_capacity = capacity;
    }

    pub fn paint<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.batches.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        pass.set_vertex_buffer(0, self.quad.slice(..));
        pass.set_vertex_buffer(1, self.instances.slice(..));
        for batch in &self.batches {
            let Some(bind) = self.atlas.bind(batch.group) else {
                continue;
            };
            pass.set_bind_group(0, bind, &[]);
            let end = batch.start + batch.count;
            pass.draw_indexed(0..6, 0, batch.start..end);
        }
    }

    /// テスト用。透過のターゲットへ描いて、乗算済み RGBA8 を読む。
    pub fn render_to_rgba(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport_px: [u32; 2],
        commands: &[DrawCommand],
    ) -> Result<FrameRgba, String> {
        let width = viewport_px[0].max(1);
        let height = viewport_px[1].max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ez-render/readback-target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ez-render/readback"),
        });
        self.prepare(device, queue, &mut encoder, [width, height], commands);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ez-render/readback-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: 0.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.paint(&mut pass);
        }
        let unpadded = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ez-render/readback-buffer"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|err| format!("device poll: {err}"))?;
        rx.recv()
            .map_err(|err| format!("readback: {err}"))?
            .map_err(|err| format!("map: {err}"))?;
        let data = slice
            .get_mapped_range()
            .map_err(|err| format!("mapped range: {err}"))?;
        let mut pixels = Vec::with_capacity((unpadded * height) as usize);
        for row in 0..height {
            let start = (row * padded) as usize;
            pixels.extend_from_slice(&data[start..start + unpadded as usize]);
        }
        drop(data);
        buffer.unmap();
        Ok(FrameRgba {
            width,
            height,
            pixels,
        })
    }

    fn geom_of(&self, cmd: &DrawCommand) -> Option<geom::CostumeGeom> {
        if !textured(cmd) {
            return None;
        }
        let src = self.costumes.get(cmd.costume as usize)?;
        Some(geom::CostumeGeom {
            center: src.center,
            size: src.size,
        })
    }

    fn group_of(&self, cmd: &DrawCommand, current: Option<usize>) -> Option<usize> {
        if !textured(cmd) {
            return Some(current.unwrap_or(0));
        }
        self.atlas
            .slots()
            .iter()
            .find(|slot| slot.costume == cmd.costume)
            .map(|slot| slot.group)
    }

    fn items(&self) -> Vec<AtlasItem> {
        let mut items = vec![AtlasItem::empty(); self.costumes.len().max(1)];
        let side = self.atlas.size() as f32;
        for (index, src) in self.costumes.iter().enumerate() {
            items[index].center_size = [src.center[0], src.center[1], src.size[0], src.size[1]];
            items[index].origin_atlas[2] = side;
            items[index].origin_atlas[3] = side;
        }
        for slot in self.atlas.slots() {
            let Some(item) = items.get_mut(slot.costume as usize) else {
                continue;
            };
            item.meta = [slot.layer, slot.w, slot.h, 1];
            item.origin_atlas = [slot.x as f32, slot.y as f32, side, side];
        }
        items
    }

    fn ensure_storage(&mut self, device: &wgpu::Device, count: usize) {
        let bytes = (count * std::mem::size_of::<AtlasItem>()) as u64;
        if bytes <= self.storage_cap {
            return;
        }
        let cap = bytes.next_power_of_two();
        self.storage = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ez-render/items"),
            size: cap,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.storage_cap = cap;
        self.storage_epoch += 1;
    }

    fn ensure_instances(&mut self, device: &wgpu::Device, count: usize) {
        let bytes = (count.max(1) * 64) as u64;
        if bytes <= self.instance_cap {
            return;
        }
        let cap = bytes.next_power_of_two();
        self.instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ez-render/instances"),
            size: cap,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.instance_cap = cap;
    }
}

fn textured(cmd: &DrawCommand) -> bool {
    cmd.kind == DrawKind::Costume as u32 || cmd.kind == DrawKind::Tint as u32
}

fn note_mip(list: &mut Vec<(u32, i16)>, costume: u32, mip: i16) {
    if let Some((_, have)) = list.iter_mut().find(|(id, _)| *id == costume) {
        *have = (*have).max(mip);
    } else {
        list.push((costume, mip));
    }
}

fn desired_mip(src: &CostumeSource, scale: f32, viewport: [u32; 2]) -> i16 {
    if src.format == CostumeFormat::Svg {
        geom::mip_bucket(scale, viewport)
    } else {
        0
    }
}

fn svg_pixels(src: &CostumeSource, mip: i16, max_dim: u32) -> (u32, u32) {
    let factor = 2f32.powi(i32::from(mip));
    let limit = max_dim.max(1);
    let w = (src.size[0].abs() * factor).round().max(1.0) as u32;
    let h = (src.size[1].abs() * factor).round().max(1.0) as u32;
    (w.min(limit), h.min(limit))
}

#[cfg(test)]
mod tests;
