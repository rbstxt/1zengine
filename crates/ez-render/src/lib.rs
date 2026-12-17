//! `DrawCommand` の列を、重ね順のままインスタンス描画する。
//!
//! 1 インスタンスは命令 64 バイトそのもの。コスチュームは 1 つのテクスチャ配列に詰めるので、
//! 同じ描き方が続く範囲を 1 回で描ける。

mod atlas;
mod fill;
pub use fill::FillMode;
mod geom;
mod plan;
pub use plan::{PlanSession, RasterCache};
mod raster;

use std::sync::Arc;

use atlas::{Atlas, AtlasItem};
use ez_core::{DrawCommand, DrawKind};
pub use resvg::usvg::fontdb;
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
    page_base: u32,
    padding: u32,
    pixel: [f32; 2],
}

struct Costume {
    source: CostumeSource,
    radius: f32,
    bounds: [f32; 4],
    /// 最初に描くときに読み込む。
    image: Option<raster::Image>,
    /// 読み込み済みかつ描画可能か。
    ready: bool,
    /// Bitmap の最大拡大倍率。SVG は INFINITY。
    max_scale: f32,
    /// 回転中心が描画範囲の内部にあるか。
    center_inside: bool,
}

const SHADER: &str = include_str!("shader.wgsl");

/// ステージの命令を wgpu で描く。`device` と `queue` は呼び出しのたびに受け取る。
pub struct Renderer {
    pipelines: [wgpu::RenderPipeline; 6],
    tint: wgpu::RenderPipeline,
    line_arc: wgpu::RenderPipeline,
    direct: wgpu::RenderPipeline,
    direct_bright: wgpu::RenderPipeline,
    batches: Vec<fill::Batch>,
    mode: FillMode,
    compiled: Vec<DrawCommand>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    items: wgpu::Buffer,
    bind: wgpu::BindGroup,
    quad: wgpu::Buffer,
    indices: wgpu::Buffer,
    instances: wgpu::Buffer,
    atlas: Atlas,
    costumes: Vec<Costume>,
    svg_options: resvg::usvg::Options<'static>,
    preload: Vec<u32>,
    drawn: Vec<DrawCommand>,
    pages: Vec<AtlasItem>,
    old_pages: Vec<AtlasItem>,
    page_base: u32,
    previous: Vec<DrawCommand>,
    viewport: [u32; 2],
    export: bool,
    incomplete: bool,
    budget: usize,
    stats: RenderStats,
    plan: Option<plan::Plan>,
    range: std::ops::Range<u32>,
    created: u64,
    max_buffer_size: u64,
    raster_cache: Option<plan::RasterCache>,
}

impl Renderer {
    pub fn new(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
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
        let pipeline = |vs, fs| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ez-render/pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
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
                    entry_point: Some(fs),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_format,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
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
        let items = items_buffer(device, 256);
        // 最初の4頂点は通常の四角形。帯の境界は両側で同じ座標を使い、濃さの印だけ変える。
        let mut vertices = vec![[0.0f32, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];
        for strip in 0..3 {
            for i in 0..=16 {
                vertices.extend([
                    [i as f32, (2 * strip) as f32],
                    [i as f32, (2 * strip + 1) as f32],
                ]);
            }
        }
        let quad = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ez-render/quad"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut indices = vec![0u16, 1, 2, 2, 1, 3];
        for start in [4, 38, 72] {
            for i in (start..start + 32).step_by(2) {
                indices.extend([i, i + 1, i + 2, i + 2, i + 1, i + 3]);
            }
        }
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ez-render/indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let instances = instance_buffer(device, 1024);
        let atlas = Atlas::new(device);
        let bind = bind_group(device, &layout, &uniform, atlas.texture(), &sampler, &items);
        Self {
            tint: pipeline("vs_main", "fs_tint"),
            line_arc: pipeline("vs_main", "fs_line_arc"),
            direct: pipeline("vs_image", "fs_direct"),
            direct_bright: pipeline("vs_image", "fs_direct_bright"),
            pipelines: [
                pipeline("vs_main", "fs_main"),
                pipeline("vs_image", "fs_image"),
                pipeline("vs_fish", "fs_fish"),
                pipeline("vs_solid", "fs_solid"),
                pipeline("vs_image", "fs_bright"),
                pipeline("vs_band", "fs_main"),
            ],
            batches: Vec::new(),
            mode: FillMode::default(),
            compiled: Vec::new(),
            layout,
            sampler,
            uniform,
            items,
            bind,
            quad,
            indices: index_buf,
            instances,
            atlas,
            costumes: Vec::new(),
            svg_options: resvg::usvg::Options::default(),
            preload: Vec::new(),
            drawn: Vec::new(),
            pages: Vec::new(),
            old_pages: Vec::new(),
            page_base: 0,
            previous: Vec::new(),
            viewport: [0; 2],
            export: false,
            incomplete: false,
            budget: 0,
            stats: RenderStats::default(),
            plan: None,
            range: 0..0,
            created: 0,
            max_buffer_size: device.limits().max_buffer_size,
            raster_cache: None,
        }
    }

    /// 計測用。次の plan または prepare から使う。
    pub fn set_fill_mode(&mut self, mode: FillMode) {
        self.mode = mode;
    }

    /// 描いた絵の使い回し先。計画を作り直しても、中身と大きさが同じ絵は再描画しない。
    pub fn set_raster_cache(&mut self, cache: plan::RasterCache) {
        self.raster_cache = Some(cache);
    }

    /// 返り値は、今ある計画の座標系を保てるか。false なら計画を作り直す。
    pub fn set_costumes(&mut self, costumes: Vec<CostumeSource>) -> bool {
        let make = |source: CostumeSource| Costume {
            bounds: [0., 0., source.size[0], source.size[1]],
            radius: geom::costume_radius(source.center, source.size),
            source,
            image: None,
            ready: false,
            max_scale: f32::INFINITY,
            center_inside: false,
        };
        if self.costumes.len() != costumes.len() {
            self.costumes = costumes.into_iter().map(make).collect();
            self.preload.clear();
            self.plan = None;
            self.atlas.reset(self.costumes.len());
            return false;
        }
        let changed = self
            .costumes
            .iter()
            .zip(&costumes)
            .enumerate()
            .filter_map(|(index, (old, new))| {
                (!same_costume_source(&old.source, new)).then_some(index)
            })
            .collect::<Vec<_>>();
        if changed.is_empty() {
            return true;
        }
        let mut replacements: Vec<Option<Costume>> = std::iter::repeat_with(|| None)
            .take(costumes.len())
            .collect();
        let mut same_geometry = vec![false; costumes.len()];
        for &index in &changed {
            let mut costume = make(costumes[index].clone());
            costume.open(&self.svg_options);
            self.costumes[index].open(&self.svg_options);
            same_geometry[index] = same_plan_geometry(&self.costumes[index], &costume);
            replacements[index] = Some(costume);
        }

        let old_costumes = std::mem::take(&mut self.costumes);
        self.costumes = old_costumes
            .into_iter()
            .zip(costumes)
            .enumerate()
            .map(|(index, (old, _source))| replacements[index].take().unwrap_or(old))
            .collect();

        let mut geometry_kept = true;
        for index in changed {
            self.atlas.reset_costume(index as u32);
            self.preload.retain(|&item| item != index as u32);
            if same_geometry[index] {
                if let Some(plan) = self.plan.as_mut() {
                    let costume = &self.costumes[index];
                    plan.update_costume(index, costume);
                }
            } else {
                geometry_kept = false;
            }
        }
        if !geometry_kept {
            self.plan = None;
            self.atlas.reset(self.costumes.len());
        }
        geometry_kept
    }

    /// SVG の文字に使う書体。書体の選び方は今の `svg_options` を保つ。
    pub fn set_fonts(&mut self, fonts: Arc<fontdb::Database>) {
        self.svg_options.fontdb = fonts;
        self.invalidate_costume_images();
    }

    /// SVG の書体と画像参照の解決をまとめて差し替える。
    pub fn set_svg_options(&mut self, options: resvg::usvg::Options<'static>) {
        self.svg_options = options;
        self.invalidate_costume_images();
    }

    fn invalidate_costume_images(&mut self) {
        for costume in &mut self.costumes {
            costume.image = None;
            costume.ready = false;
            costume.max_scale = f32::INFINITY;
            costume.center_inside = false;
        }
        self.plan = None;
        self.atlas.reset(self.costumes.len());
    }

    /// このあと使う素材。`prepare` のたびに、まだ載っていないものを 1 枚ずつ載せる。
    pub fn preload(&mut self, indices: &[u32]) {
        self.preload.clear();
        self.preload.extend(indices.iter().rev().copied());
    }

    pub fn stats(&self) -> RenderStats {
        self.stats
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _encoder: &mut wgpu::CommandEncoder,
        viewport_px: [u32; 2],
        commands: &[DrawCommand],
    ) {
        if self.plan.take().is_some() {
            self.atlas.reset(self.costumes.len());
        }
        let viewport = [viewport_px[0].max(1), viewport_px[1].max(1)];
        let pixel = geom::pixel_stage(viewport);
        let texture = self.atlas.texture().clone();
        self.atlas.begin_frame();
        std::mem::swap(&mut self.previous, &mut self.drawn);
        self.drawn.clear();
        std::mem::swap(&mut self.pages, &mut self.old_pages);
        self.pages.clear();
        self.budget = if self.export { usize::MAX } else { 1 };
        self.incomplete = false;
        if !self.export {
            self.preview_missing(device, queue, commands, pixel);
        }
        let mut accepted = 0;
        for cmd in commands {
            if !textured(cmd) {
                if !geom::discard(cmd, 0.0, pixel) {
                    self.drawn.push(*cmd);
                    accepted += 1;
                }
                continue;
            }
            let Some(costume) = self.costumes.get_mut(cmd.costume as usize) else {
                continue;
            };
            if cmd.is_transparent() || cmd.a[2] == 0. {
                continue;
            }
            if costume.source.format == CostumeFormat::Svg && costume.image.is_none() {
                costume.open(&self.svg_options);
            }
            if geom::discard(cmd, costume.radius, pixel) {
                continue;
            }
            let cmd = &with_skin(*cmd, costume.source.size);
            let level = geom::mip_bucket(cmd.a[2], pixel);
            let mut fallback = level;
            if costume.source.format == CostumeFormat::Svg {
                let [_, _, w, h] = costume.bounds;
                let side = w.max(h);
                if side * 2f32.powi(level.into()) > if warped(cmd) { 2048. } else { 1024. } {
                    if self.tiles(device, queue, cmd, level) {
                        accepted += 1;
                        continue;
                    }
                    if self.export {
                        self.incomplete = true;
                        break;
                    }
                    if level > -6 && self.tiles(device, queue, cmd, level - 1) {
                        accepted += 1;
                        continue;
                    }
                    fallback = ((256. / side).log2().floor() as i16).clamp(-6, level);
                }
            }
            if let Some(slot) = self.slot(device, queue, cmd.costume, fallback) {
                accepted += 1;
                self.drawn.push(DrawCommand {
                    costume: slot,
                    ..*cmd
                });
            }
        }
        if !self.export || commands.is_empty() {
            while self.budget > 0 {
                let Some(index) = self.preload.pop() else {
                    break;
                };
                self.slot(device, queue, index, geom::mip_bucket(100., pixel));
                if self.atlas.changed() {
                    break;
                }
            }
        }
        self.sync_items(device, queue, viewport, *self.atlas.texture() != texture);
        self.upload_frame(device, queue);
        let (atlas_texels, atlas_capacity) = self.atlas.texels();
        self.stats = RenderStats {
            received: commands.len() as u32,
            discarded: (commands.len() - accepted) as u32,
            draw_calls: self.range.len() as u32,
            atlas_texels,
            atlas_capacity,
        };
    }

    fn upload_frame(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> usize {
        self.batches.clear();
        let skipped = if self.mode == FillMode::Original {
            if !self.drawn.is_empty() {
                self.batches.push(fill::Batch {
                    shader: fill::Shader::General,
                    instances: 0..self.drawn.len() as u32,
                });
            }
            0
        } else {
            self.compiled.clear();
            let mut extra = (self.max_buffer_size as usize / 64)
                .saturating_sub(self.drawn.len())
                .min(self.drawn.len().max(16));
            let skipped = fill::compile(
                self.mode,
                &self.atlas,
                &self.drawn,
                &mut self.compiled,
                &mut self.batches,
                &mut extra,
            );
            std::mem::swap(&mut self.drawn, &mut self.compiled);
            skipped
        };
        self.range = 0..self.batches.len() as u32;
        let bytes: &[u8] = bytemuck::cast_slice(&self.drawn);
        let resized = bytes.len() as u64 > self.instances.size();
        if resized {
            self.instances = instance_buffer(device, self.drawn.len().next_power_of_two());
        }
        let prev_bytes: &[u8] = bytemuck::cast_slice(&self.previous);
        if !bytes.is_empty() && (resized || prev_bytes != bytes) {
            queue.write_buffer(&self.instances, 0, bytes);
        }
        skipped
    }

    fn sync_items(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport: [u32; 2],
        mut rebind: bool,
    ) {
        let pixel = geom::pixel_stage(viewport);
        let mut dirty = self.atlas.take_dirty();
        let items = self.atlas.items();
        let total = items.len() + self.pages.len();
        let resized = (total * size_of::<AtlasItem>()) as u64 > self.items.size();
        if resized {
            self.items = items_buffer(device, total.next_power_of_two());
            dirty = 0..items.len();
            rebind = true;
        }
        if !dirty.is_empty() {
            queue.write_buffer(
                &self.items,
                (dirty.start * size_of::<AtlasItem>()) as u64,
                bytemuck::cast_slice(&items[dirty]),
            );
        }
        let page_base = if self.pages.is_empty() {
            0
        } else {
            items.len() as u32
        };
        if !self.pages.is_empty()
            && (resized || self.page_base != page_base || self.pages != self.old_pages)
        {
            queue.write_buffer(
                &self.items,
                std::mem::size_of_val(items) as u64,
                bytemuck::cast_slice(&self.pages),
            );
        }
        if rebind {
            self.bind = bind_group(
                device,
                &self.layout,
                &self.uniform,
                self.atlas.texture(),
                &self.sampler,
                &self.items,
            );
        }
        let frame = FrameUniform {
            page_base,
            padding: 0,
            pixel,
        };
        if self.viewport != viewport || self.page_base != page_base {
            self.page_base = page_base;
            self.viewport = viewport;
            queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&frame));
        }
    }

    // 命令が交互に並ぶときも描画回数を増やさず、混在する範囲は従来どおり描く。
    fn general_pipeline(&self, batch: &fill::Batch) -> &wgpu::RenderPipeline {
        let commands = &self.drawn[batch.instances.start as usize..batch.instances.end as usize];
        if self.atlas.bordered && commands.iter().all(|c| c.kind == DrawKind::Tint as u32) {
            return &self.tint;
        }
        if commands.iter().all(|c| {
            c.kind == DrawKind::Line as u32
                || c.kind == DrawKind::SoftLine as u32
                || c.kind == DrawKind::Arc as u32
        }) {
            return &self.line_arc;
        }
        &self.pipelines[fill::Shader::General as usize]
    }

    pub fn paint(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.range.is_empty() {
            return;
        }
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        pass.set_vertex_buffer(0, self.quad.slice(..));
        pass.set_vertex_buffer(1, self.instances.slice(..));
        pass.set_bind_group(0, &self.bind, &[]);
        for batch in &self.batches[self.range.start as usize..self.range.end as usize] {
            let pipeline = match (self.atlas.bordered, batch.shader) {
                (_, fill::Shader::General) => self.general_pipeline(batch),
                (true, fill::Shader::Image) => &self.direct,
                (true, fill::Shader::Bright) => &self.direct_bright,
                _ => &self.pipelines[batch.shader as usize],
            };
            pass.set_pipeline(pipeline);
            let indices = if batch.shader == fill::Shader::Band {
                6..294
            } else {
                0..6
            };
            pass.draw_indexed(indices, 0, batch.instances.clone());
        }
    }

    // 先頭の大きな絵のタイルを待たず、後ろの絵にも先に代替画像を用意する。
    fn preview_missing(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        commands: &[DrawCommand],
        pixel: [f32; 2],
    ) {
        for cmd in commands {
            if !textured(cmd) || cmd.is_transparent() || cmd.a[2] == 0. {
                continue;
            }
            let Some(c) = self.costumes.get_mut(cmd.costume as usize) else {
                continue;
            };
            c.open(&self.svg_options);
            if geom::discard(cmd, c.radius, pixel) || matches!(c.image, Some(raster::Image::Broken))
            {
                continue;
            }
            let level = geom::mip_bucket(cmd.a[2], pixel);
            let side = c.bounds[2].max(c.bounds[3]);
            let preview = ((256. / side).log2().floor() as i16).clamp(-6, level);
            if self.atlas.find(cmd.costume, level).is_none() {
                self.slot(device, queue, cmd.costume, preview);
                if self.budget == 0 {
                    break;
                }
            }
        }
    }

    /// 表示倍率に合う段の絵を載せる。
    fn slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        index: u32,
        bucket: i16,
    ) -> Option<u32> {
        let costume = self.costumes.get_mut(index as usize)?;
        costume.open(&self.svg_options);
        let image = costume.image.as_mut()?;
        let [x, y, w, h] = costume.bounds;
        let level = match image {
            raster::Image::Svg(_) => bucket,
            // 元の画素数を超えて拡大しても細かくならないので、0 で止める。
            raster::Image::Bitmap(native, _) => {
                let native = (*native as f32 / w.abs().max(1e-3)).log2().round() as i16;
                (bucket - native).clamp(-6, 0)
            }
            raster::Image::Broken => return None,
        };
        if let Some(slot) = self.atlas.find(index, level) {
            return Some(slot);
        }
        if self.budget == 0 {
            return (-6..level).rev().find_map(|l| self.atlas.find(index, l));
        }
        self.budget -= 1;
        let scale = 2f32.powi(i32::from(level));
        let (pw, ph) = match image {
            raster::Image::Bitmap(w, h) => (*w as f32 * scale, *h as f32 * scale),
            _ => (w.abs() * scale, h.abs() * scale),
        };
        let fit = (self.atlas.side() as f32 / pw.max(ph)).min(1.0);
        let pw = (pw * fit).round().max(1.0) as u32;
        let ph = (ph * fit).round().max(1.0) as u32;
        let Some(decoded) = raster::rasterize(&costume.source, image, pw, ph, costume.bounds)
        else {
            *image = raster::Image::Broken;
            return None;
        };
        let [cx, cy] = costume.source.center;
        self.created += 1;
        self.atlas.insert(
            device,
            queue,
            index,
            (level, None),
            [cx - x, cy - y, w, h],
            &decoded,
        )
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
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ez-render/readback"),
        });
        self.export = true;
        self.prepare(device, queue, &mut encoder, [width, height], commands);
        self.export = false;
        if self.incomplete {
            return Err("The scaled SVG exceeds the atlas limit".into());
        }
        self.read_frame(device, queue, encoder, width, height)
    }

    fn read_frame(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut encoder: wgpu::CommandEncoder,
        width: u32,
        height: u32,
    ) -> Result<FrameRgba, String> {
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
}

fn items_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ez-render/items"),
        size: (count * size_of::<AtlasItem>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn instance_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ez-render/instances"),
        size: (count * size_of::<DrawCommand>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    texture: &wgpu::Texture,
    sampler: &wgpu::Sampler,
    items: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ez-render/frame"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: items.as_entire_binding(),
            },
        ],
    })
}

fn textured(cmd: &DrawCommand) -> bool {
    cmd.kind == DrawKind::Costume as u32 || cmd.kind == DrawKind::Tint as u32
}

/// 素材の公称サイズを読む。SVG は `width` / `height` / `viewBox`、PNG と JPEG は画素数。
pub fn measure_costume(
    bytes: &[u8],
    format: CostumeFormat,
    options: &resvg::usvg::Options,
) -> Option<[f32; 2]> {
    match format {
        CostumeFormat::Svg => {
            let tree = resvg::usvg::Tree::from_data(bytes, options).ok()?;
            let size = tree.size();
            (size.width() > 0.0 && size.height() > 0.0).then_some([size.width(), size.height()])
        }
        CostumeFormat::Png | CostumeFormat::Jpeg => {
            image::ImageReader::new(std::io::Cursor::new(bytes))
                .with_guessed_format()
                .ok()?
                .into_dimensions()
                .ok()
                .map(|(w, h)| [w as f32, h as f32])
        }
    }
}

/// 一覧用の小さい絵を作る。返す画素は乗算済み RGBA8。
pub fn costume_preview(
    bytes: Arc<[u8]>,
    format: CostumeFormat,
    max_side: u32,
    options: &resvg::usvg::Options,
) -> Option<FrameRgba> {
    // サイズ読み取りと描画で二重に解析しないよう、開いた結果から大きさも取る。
    let probe = CostumeSource {
        bytes: Arc::clone(&bytes),
        format,
        center: [0.0, 0.0],
        size: [1.0, 1.0],
    };
    let image = raster::open(&probe, options);
    let [natural_w, natural_h] = match &image {
        raster::Image::Svg(tree) => {
            let size = tree.size();
            (size.width() > 0.0 && size.height() > 0.0).then_some([size.width(), size.height()])?
        }
        raster::Image::Bitmap(width, height) => [*width as f32, *height as f32],
        raster::Image::Broken => return None,
    };
    let scale = f32::min(
        max_side.max(1) as f32 / natural_w.max(1.0),
        max_side.max(1) as f32 / natural_h.max(1.0),
    );
    let width = (natural_w * scale).round().max(1.0) as u32;
    let height = (natural_h * scale).round().max(1.0) as u32;
    let source = CostumeSource {
        bytes,
        format,
        center: [natural_w / 2.0, natural_h / 2.0],
        size: [natural_w, natural_h],
    };
    let decoded = raster::rasterize(
        &source,
        &image,
        width,
        height,
        [0.0, 0.0, natural_w, natural_h],
    )?;
    Some(FrameRgba {
        width: decoded.width,
        height: decoded.height,
        pixels: decoded.premul,
    })
}

fn same_costume_source(a: &CostumeSource, b: &CostumeSource) -> bool {
    a.format == b.format
        && a.center == b.center
        && a.size == b.size
        && Arc::ptr_eq(&a.bytes, &b.bytes)
}

/// 計画済みの切り抜きと倍率を保てるか。絵の中身だけの違いなら true。
fn same_plan_geometry(old: &Costume, new: &Costume) -> bool {
    old.source.center == new.source.center
        && old.source.size == new.source.size
        && old.bounds == new.bounds
        && old.radius == new.radius
        && old.ready == new.ready
        && old.max_scale == new.max_scale
        && old.center_inside == new.center_inside
}

impl Costume {
    fn open(&mut self, options: &resvg::usvg::Options) {
        if self.image.is_some() {
            return;
        }
        let image = raster::open(&self.source, options);
        self.bounds = image.bounds(self.source.size);
        let [x, y, w, h] = self.bounds;
        let [cx, cy] = self.source.center;
        self.radius = geom::costume_radius([cx - x, cy - y], [w, h]);
        match &image {
            raster::Image::Bitmap(bw, bh) => {
                self.ready = true;
                self.max_scale = (*bw as f32 / w).max(*bh as f32 / h);
            }
            raster::Image::Svg(_) => {
                self.ready = true;
                self.max_scale = f32::INFINITY;
            }
            raster::Image::Broken => {
                self.ready = false;
                self.max_scale = f32::INFINITY;
            }
        }
        self.center_inside = w > 0.
            && h > 0.
            && x < cx
            && cx < x + w
            && y < cy
            && cy < y + h
            && cx.abs() < 1e4
            && cy.abs() < 1e4;
        self.image = Some(image);
    }
}

// 転送用の命令ではブロック番号と予備欄に公称寸法を入れる。
fn with_skin(mut cmd: DrawCommand, size: [f32; 2]) -> DrawCommand {
    if cmd.kind == DrawKind::Costume as u32 && cmd.b[3] != 0. {
        [cmd.block, cmd.reserved] = size.map(f32::to_bits);
    }
    cmd
}

fn warped(cmd: &DrawCommand) -> bool {
    cmd.kind == DrawKind::Costume as u32 && (cmd.b[1..] != [0.; 3] || cmd.c[0] != 0.)
}

impl Renderer {
    fn tiles(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cmd: &DrawCommand,
        level: i16,
    ) -> bool {
        const STEP: u32 = 336;
        let costume = &self.costumes[cmd.costume as usize];
        let [x, y, w, h] = costume.bounds;
        let [cx, cy] = costume.source.center;
        let [px, py, size, dir] = cmd.a;
        let (sn, cs) = (dir - 90.).to_radians().sin_cos();
        let inv = 100. / size;
        let mx = cx - (cs * px - sn * py) * inv;
        let my = cy + (sn * px + cs * py) * inv;
        let dx = (240. * cs.abs() + 180. * sn.abs()) * inv.abs();
        let dy = (240. * sn.abs() + 180. * cs.abs()) * inv.abs();
        let unit = 2f32.powi(-i32::from(level));
        let span = STEP as f32 * unit;
        let warp = warped(cmd);
        let [mx, my, dx, dy] = if warp {
            geom::warped_bounds(cmd, costume.bounds, [mx, my, dx, dy], costume.source.size)
        } else {
            [mx, my, dx, dy]
        };
        let left = ((mx - dx).max(x) / span).floor() as i32;
        let top = ((my - dy).max(y) / span).floor() as i32;
        let right = ((mx + dx).min(x + w) / span).ceil() as i32;
        let bottom = ((my + dy).min(y + h) / span).ceil() as i32;
        if right <= left || bottom <= top {
            return true;
        }
        if right.abs_diff(left).saturating_mul(bottom.abs_diff(top)) > 1024 {
            return false;
        }
        let start = self.drawn.len();
        let page = self.pages.len();
        if warp {
            // 効果をかけた後の座標から、参照するタイルを選ぶ。
            self.pages.push(AtlasItem {
                place: [1, 0, 0, (right - left) as u32],
                center_size: [cx - x, cy - y, w, h],
                crop: [
                    x / span - left as f32,
                    y / span - top as f32,
                    w / span,
                    h / span,
                ],
                origin: [(right - left) as f32, (bottom - top) as f32, 0., 0.],
            });
        }
        for j in top..bottom {
            for i in left..right {
                let xy = [i, j];
                let slot = self.atlas.tile(cmd.costume, level, xy).or_else(|| {
                    self.budget = self.budget.checked_sub(1)?;
                    // 補間する両側の画素を隣と共有する。
                    let x = i as f32 * span - unit;
                    let y = j as f32 * span - unit;
                    let extent = span + 2. * unit;
                    let decoded = raster::rasterize(
                        &costume.source,
                        costume.image.as_ref()?,
                        STEP + 2,
                        STEP + 2,
                        [x, y, extent, extent],
                    )?;
                    self.created += 1;
                    self.atlas.insert(
                        device,
                        queue,
                        cmd.costume,
                        (level, Some(xy)),
                        [cx - x, cy - y, extent, extent],
                        &decoded,
                    )
                });
                let Some(slot) = slot else {
                    self.pages.truncate(page);
                    self.drawn.truncate(start);
                    return false;
                };
                if warp {
                    self.pages.push(self.atlas.items()[slot as usize]);
                } else {
                    self.drawn.push(DrawCommand {
                        costume: slot,
                        ..*cmd
                    });
                }
            }
        }
        if warp {
            self.drawn.push(DrawCommand {
                costume: (page as u32) | 0x8000_0000,
                ..*cmd
            });
        }
        true
    }
}

#[cfg(test)]
mod tests;
