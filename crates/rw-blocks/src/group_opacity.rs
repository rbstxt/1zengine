//! SVG group opacity for transparent-orphans/userstyle.css. Each root stack
//! resolves over transparent pixels before its opacity affects the workspace.
use super::*;

pub(crate) struct Image {
    pub pixels: Arc<egui::ColorImage>,
    pub rect: Rect,
    pub uv: Rect,
}

impl Image {
    fn load(
        painter: &Painter,
        source: egui::ImageSource<'static>,
        rect: Rect,
        flip_x: bool,
    ) -> Option<Self> {
        let uri = match source {
            egui::ImageSource::Bytes { uri, bytes } => {
                painter.ctx().include_bytes(uri.clone(), bytes);
                uri
            }
            egui::ImageSource::Uri(uri) => uri,
            egui::ImageSource::Texture(_) => return None,
        };
        let hint = media_size_hint(rect, painter.pixels_per_point(), true);
        let egui::load::ImagePoll::Ready { image } =
            painter.ctx().try_load_image(&uri, hint).ok()?
        else {
            return None;
        };
        let (left, right) = if flip_x { (1.0, 0.0) } else { (0.0, 1.0) };
        Some(Self {
            pixels: image,
            rect,
            uv: Rect::from_min_max(pos2(left, 0.0), pos2(right, 1.0)),
        })
    }

    fn mesh(&self, tint: Color32) -> egui::Mesh {
        let mut mesh = egui::Mesh::default();
        mesh.add_rect_with_uv(self.rect, self.uv, tint);
        mesh
    }
}

struct Group {
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    script: usize,
    opacity: f32,
    ranges: Vec<Range<u32>>,
    filters: Range<usize>,
    decoration: Range<usize>,
    ink: Rect,
}

struct Decoration {
    texture: usize,
    indices: Range<u32>,
}

pub(super) struct Scene {
    groups: Vec<Group>,
    vertices: Vec<TextVertex>,
    indices: Vec<u32>,
    decorations: Vec<Decoration>,
    textures: Vec<Arc<egui::ColorImage>>,
}

impl Scene {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn collect(
        painter: &Painter,
        layout: &Layout,
        visible: &[(usize, Rect)],
        world: Rect,
        view: View,
        slot: egui::Id,
        glowing_scripts: Option<&BTreeSet<Id>>,
        filters: Vec<(usize, Image)>,
    ) -> Self {
        let mut scene = Self {
            groups: Vec::new(),
            vertices: Vec::new(),
            indices: Vec::new(),
            decorations: Vec::new(),
            textures: Vec::new(),
        };
        let mut filters_by_script = FxHashMap::<usize, Vec<Image>>::default();
        let mut group_scripts = visible.to_vec();
        for (idx, image) in filters {
            filters_by_script.entry(idx).or_default().push(image);
        }
        for &idx in filters_by_script.keys() {
            if let Err(insertion) = group_scripts.binary_search_by_key(&idx, |&(index, _)| index) {
                group_scripts.insert(insertion, (idx, layout.scripts[idx].bounds));
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let (font, mut text_shapes) = {
            let layer = egui::LayerId::new(egui::Order::Background, slot.with("opacity-text"));
            let capture = painter.clone().with_layer_id(layer);
            let shapes = group_scripts
                .iter()
                .map(|&(idx, _)| {
                    draw_script_text_fallback(&capture, layout, idx, world, view);
                    painter.ctx().graphics_mut(|layers| {
                        std::mem::take(layers.entry(layer))
                            .all_entries()
                            .cloned()
                            .collect()
                    })
                })
                .collect::<Vec<_>>();
            let font = Arc::new(painter.ctx().fonts(|fonts| fonts.image()));
            (font, shapes.into_iter())
        };
        for (idx, bounds) in group_scripts {
            let script = &layout.scripts[idx];
            let mut ranges = Vec::new();
            let mut ink = Rect::NOTHING;
            for chunk in &script.chunks {
                if !chunk.indices.is_empty() && chunk.ink.intersects(world) {
                    push_coalesced(&mut ranges, chunk.indices.clone());
                    ink = ink.union(view.rect(chunk.ink));
                }
            }
            let filter_start = scene.decorations.len();
            for filter in filters_by_script.remove(&idx).into_iter().flatten() {
                ink = ink.union(filter.rect);
                scene.push(filter.mesh(Color32::WHITE), filter.pixels, view);
            }
            let start = scene.decorations.len();
            let vertex_start = scene.vertices.len();
            #[cfg(not(target_arch = "wasm32"))]
            for primitive in painter.ctx().tessellate(
                text_shapes.next().unwrap_or_default(),
                painter.pixels_per_point(),
            ) {
                if let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive {
                    scene.push(mesh, Arc::clone(&font), view);
                }
            }
            let mut emit = |source, rect, flip, tint: Color32| {
                if let Some(image) = Image::load(painter, source, rect, flip) {
                    scene.push(image.mesh(tint), image.pixels, view);
                }
            };
            for image in &layout.fallback_images[script.image_range.clone()] {
                if image.rect.intersects(world)
                    && let Some(source) = media_source(painter.ctx(), &image.source)
                {
                    emit(source, view.rect(image.rect), image.flip_x, Color32::WHITE);
                }
            }
            draw_cat_faces(
                painter,
                layout,
                &[(idx, bounds)],
                view,
                slot,
                glowing_scripts,
                emit,
            );
            for vertex in &scene.vertices[vertex_start..] {
                ink.extend_with(view.point(vertex.pos.into()));
            }
            scene.groups.push(Group {
                script: idx,
                opacity: script.opacity,
                ranges,
                filters: filter_start..start,
                decoration: start..scene.decorations.len(),
                ink,
            });
        }
        scene
    }

    fn push(&mut self, mesh: egui::Mesh, pixels: Arc<egui::ColorImage>, view: View) {
        let texture = self
            .textures
            .iter()
            .position(|image| Arc::ptr_eq(image, &pixels))
            .unwrap_or_else(|| {
                self.textures.push(pixels);
                self.textures.len() - 1
            });
        let vertex_base = self.vertices.len() as u32;
        self.vertices
            .extend(mesh.vertices.into_iter().map(|v| TextVertex {
                pos: view.world(v.pos).into(),
                uv: v.uv.into(),
                color: v.color.to_array(),
            }));
        let start = self.indices.len() as u32;
        self.indices
            .extend(mesh.indices.into_iter().map(|index| index + vertex_base));
        self.decorations.push(Decoration {
            indices: start..self.indices.len() as u32,
            texture,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        format: wgpu::TextureFormat,
        blocks: &super::Pipelines,
        pipelines: &Pipelines,
        view_binding: &wgpu::BindGroup,
        uniform: Uniform,
        viewport_min: Pos2,
        solid: Option<&GpuSolidBatch>,
        #[cfg(target_arch = "wasm32")] text: Option<(&GpuTextAtlas, &GpuTextBatch)>,
        previous_output: Option<Output>,
    ) -> Output {
        let extent = wgpu::Extent3d {
            width: (uniform.size[0] * uniform.ppp).round() as u32,
            height: (uniform.size[1] * uniform.ppp).round() as u32,
            depth_or_array_layers: 1,
        };
        let output = previous_output
            .filter(|output| output.extent == extent && output.format == format)
            .unwrap_or_else(|| Output::new(device, pipelines, extent, format));
        let decorations = Decorations::new(self, device, queue, blocks, pipelines);
        drop(render_pass(
            encoder,
            &output.view,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        ));
        let mut opacity_bindings = FxHashMap::default();
        for group in &self.groups {
            if group.opacity <= 0.0 {
                continue;
            }
            let isolated = group.opacity < 1.0;
            // Include the raster fringe beyond the world-space ink bounds.
            let clip = group.ink.expand(2.0 / uniform.ppp);
            let origin = viewport_min.to_vec2();
            let clip = egui::epaint::ViewportInPixels::from_points(
                &clip.translate(-origin),
                uniform.ppp,
                [extent.width, extent.height],
            );
            if clip.width_px == 0 || clip.height_px == 0 {
                continue;
            }
            let (target, load) = if isolated {
                (
                    &output.scratch,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                )
            } else {
                (&output.view, wgpu::LoadOp::Load)
            };
            {
                let mut pass = render_pass(encoder, target, load);
                decorations.draw(&mut pass, pipelines, view_binding, group.filters.clone());
                if let Some(batch) = solid {
                    pass.set_pipeline(&blocks.solid);
                    pass.set_bind_group(0, view_binding, &[]);
                    pass.set_vertex_buffer(0, batch.vertices.slice(..));
                    pass.set_index_buffer(batch.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for range in &group.ranges {
                        pass.draw_indexed(range.clone(), 0, 0..1);
                    }
                }
                #[cfg(target_arch = "wasm32")]
                if let Some((atlas, batch)) = text
                    && let Some(range) = batch.script_index_ranges.get(group.script)
                    && !range.is_empty()
                {
                    pass.set_pipeline(&blocks.text);
                    pass.set_bind_group(0, view_binding, &[]);
                    pass.set_bind_group(1, &atlas.bind_group, &[]);
                    pass.set_vertex_buffer(0, batch.vertices.slice(..));
                    pass.set_index_buffer(batch.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(range.clone(), 0, 0..1);
                }
                decorations.draw(&mut pass, pipelines, view_binding, group.decoration.clone());
            }
            if isolated {
                let binding = opacity_bindings
                    .entry(group.opacity.to_bits())
                    .or_insert_with(|| pipelines.bind(device, &output.scratch, group.opacity));
                let mut pass = render_pass(encoder, &output.view, wgpu::LoadOp::Load);
                pass.set_scissor_rect(
                    clip.left_px as u32,
                    clip.top_px as u32,
                    clip.width_px as u32,
                    clip.height_px as u32,
                );
                pass.set_pipeline(&pipelines.composite);
                pass.set_bind_group(0, &*binding, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        output
    }
}

struct Decorations<'a> {
    scene: &'a Scene,
    buffers: Option<(wgpu::Buffer, wgpu::Buffer)>,
    textures: Vec<wgpu::BindGroup>,
}

impl<'a> Decorations<'a> {
    fn new(
        scene: &'a Scene,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        blocks: &super::Pipelines,
        pipelines: &Pipelines,
    ) -> Self {
        let buffers = (!scene.indices.is_empty()).then(|| {
            (
                buffer(
                    device,
                    "Stack decoration vertices",
                    wgpu::BufferUsages::VERTEX,
                    bytemuck::cast_slice(&scene.vertices),
                ),
                buffer(
                    device,
                    "Stack decoration indices",
                    wgpu::BufferUsages::INDEX,
                    bytemuck::cast_slice(&scene.indices),
                ),
            )
        });
        let textures = scene
            .textures
            .iter()
            .map(|image| {
                let [width, height] = image.size.map(|n| n as u32);
                let extent = wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                };
                let texture = new_texture(
                    device,
                    extent,
                    wgpu::TextureFormat::Rgba8Unorm,
                    wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                );
                queue.write_texture(
                    texture.as_image_copy(),
                    image.as_raw(),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * width),
                        rows_per_image: None,
                    },
                    extent,
                );
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Stack decoration"),
                    layout: &blocks.atlas_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(
                                &texture.create_view(&Default::default()),
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&pipelines.sampler),
                        },
                    ],
                })
            })
            .collect();
        Self {
            scene,
            buffers,
            textures,
        }
    }

    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipelines: &Pipelines,
        view: &wgpu::BindGroup,
        range: Range<usize>,
    ) {
        if let Some((vertices, indices)) = &self.buffers
            && !range.is_empty()
        {
            pass.set_pipeline(&pipelines.decoration);
            pass.set_bind_group(0, view, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            for decoration in &self.scene.decorations[range] {
                pass.set_bind_group(1, &self.textures[decoration.texture], &[]);
                pass.draw_indexed(decoration.indices.clone(), 0, 0..1);
            }
        }
    }
}

pub(super) struct Output {
    pub(super) binding: wgpu::BindGroup,
    view: wgpu::TextureView,
    scratch: wgpu::TextureView,
    extent: wgpu::Extent3d,
    format: wgpu::TextureFormat,
}

impl Output {
    fn new(
        device: &wgpu::Device,
        pipelines: &Pipelines,
        extent: wgpu::Extent3d,
        format: wgpu::TextureFormat,
    ) -> Self {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let view = new_texture(device, extent, format, usage).create_view(&Default::default());
        let scratch = new_texture(device, extent, format, usage).create_view(&Default::default());
        Self {
            binding: pipelines.bind(device, &view, 1.0),
            view,
            scratch,
            extent,
            format,
        }
    }
}

pub(super) struct Pipelines {
    pub(super) composite: wgpu::RenderPipeline,
    decoration: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl Pipelines {
    pub(super) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        blocks: &super::Pipelines,
    ) -> Self {
        let module = device.create_shader_module(wgpu::include_wgsl!("blocks.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Stack opacity"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline = |bindings: &[Option<&wgpu::BindGroupLayout>],
                        vertex,
                        fragment,
                        buffers: &[Option<wgpu::VertexBufferLayout<'_>>]| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Stack opacity"),
                bind_group_layouts: bindings,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    buffers,
                    compilation_options: Default::default(),
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            composite: pipeline(&[Some(&layout)], "vs_mip", "fs_group", &[]),
            decoration: pipeline(
                &[Some(&blocks.view_bgl), Some(&blocks.atlas_bgl)],
                "vs_decoration",
                "fs_decoration",
                &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<TextVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4],
                })],
            ),
            layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        }
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        opacity: f32,
    ) -> wgpu::BindGroup {
        let alpha = buffer(
            device,
            "Stack opacity",
            wgpu::BufferUsages::UNIFORM,
            bytemuck::bytes_of(&opacity),
        );
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Stack opacity"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: alpha.as_entire_binding(),
                },
            ],
        })
    }
}

fn buffer(
    device: &wgpu::Device,
    label: &str,
    usage: wgpu::BufferUsages,
    contents: &[u8],
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents,
        usage,
    })
}

fn new_texture(
    device: &wgpu::Device,
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Block stack opacity"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn render_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Block stack opacity"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}
