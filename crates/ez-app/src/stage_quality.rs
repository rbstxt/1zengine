//! ステージの画質選択と、表示サイズから切り離した描画先の大きさ。

use egui::{Align2, Rect, Sense, Ui, pos2, vec2};
use rw_theme::Theme;
use serde::{Deserialize, Serialize};

use crate::text;

const QUALITY_ID: &str = "ez-app/stage-quality";
const RESIZE_QUIET_SECONDS: f64 = 0.1;
const DOWNGRADE_MARGIN: f32 = 1.1;
const TIER_COUNT: usize = 4;

/// 保存する画質。`Auto` 以外は 480 × 360 から 1、2、3、4 倍した枠。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    #[default]
    Auto,
    Size480,
    Size960,
    Size1440,
    Size1920,
}

impl Quality {
    const ALL: [Self; 5] = [
        Self::Auto,
        Self::Size480,
        Self::Size960,
        Self::Size1440,
        Self::Size1920,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Size480 => "480 × 360",
            Self::Size960 => "960 × 720",
            Self::Size1440 => "1440 × 1080",
            Self::Size1920 => "1920 × 1440",
        }
    }

    fn tier(self) -> Option<usize> {
        match self {
            Self::Auto => None,
            Self::Size480 => Some(0),
            Self::Size960 => Some(1),
            Self::Size1440 => Some(2),
            Self::Size1920 => Some(3),
        }
    }
}

/// egui の永続化したメモリに置いた選択を読む。
pub fn selected_quality(ctx: &egui::Context) -> Quality {
    ctx.data_mut(|data| data.get_persisted(egui::Id::unique(QUALITY_ID)))
        .unwrap_or_default()
}

fn set_selected_quality(ctx: &egui::Context, quality: Quality) {
    ctx.data_mut(|data| {
        data.insert_persisted(egui::Id::unique(QUALITY_ID), quality);
    });
}

/// 作品のステージ比を保ったまま、480 × 360 の倍数の枠に収めた画素数。
pub fn tier_size(stage: [u32; 2], tier: usize) -> [u32; 2] {
    let scale = u64::from(tier.min(TIER_COUNT - 1) as u32 + 1);
    let frame = [480 * scale, 360 * scale];
    let stage = [u64::from(stage[0].max(1)), u64::from(stage[1].max(1))];
    if stage[0] * frame[1] >= frame[0] * stage[1] {
        let height = (frame[0] * stage[1] + stage[0] / 2) / stage[0];
        [frame[0] as u32, height.max(1) as u32]
    } else {
        let width = (frame[1] * stage[0] + stage[1] / 2) / stage[1];
        [width.max(1) as u32, frame[1] as u32]
    }
}

fn tier_covers(stage: [u32; 2], viewport: [u32; 2], margin: f32, tier: usize) -> bool {
    let size = tier_size(stage, tier);
    f32::max(1.0, size[0] as f32) >= viewport[0] as f32 * margin
        && f32::max(1.0, size[1] as f32) >= viewport[1] as f32 * margin
}

fn first_covering_tier(stage: [u32; 2], viewport: [u32; 2], margin: f32) -> usize {
    (0..TIER_COUNT)
        .find(|&tier| tier_covers(stage, viewport, margin, tier))
        .unwrap_or(TIER_COUNT - 1)
}

/// 上げるときは足りなくなった時点で、下げるときは余裕ができてから段を選ぶ。
pub fn auto_tier_after(current: usize, stage: [u32; 2], viewport: [u32; 2]) -> usize {
    let current = current.min(TIER_COUNT - 1);
    let required = first_covering_tier(stage, viewport, 1.0);
    if required > current {
        return required;
    }
    let comfortable = first_covering_tier(stage, viewport, DOWNGRADE_MARGIN);
    if comfortable < current {
        comfortable
    } else {
        current
    }
}

/// Auto の段と、リサイズ中の保留。表示の画素数は計画の鍵に入れない。
#[derive(Clone, Copy, Debug, Default)]
pub struct QualityControl {
    auto_tier: usize,
    viewport_seen: Option<[u32; 2]>,
    viewport_changed_at: f64,
    was_resizing: bool,
}

impl QualityControl {
    pub fn desired_size(
        &mut self,
        selection: Quality,
        stage: [u32; 2],
        viewport: [u32; 2],
        resizing: bool,
        now: f64,
    ) -> [u32; 2] {
        if let Some(tier) = selection.tier() {
            return tier_size(stage, tier);
        }
        let first = self.viewport_seen.is_none();
        if self.viewport_seen != Some(viewport) {
            self.viewport_seen = Some(viewport);
            self.viewport_changed_at = now;
            if first {
                self.auto_tier = first_covering_tier(stage, viewport, 1.0);
            }
        }
        let released = self.was_resizing && !resizing;
        self.was_resizing = resizing;
        if !resizing && (released || now - self.viewport_changed_at >= RESIZE_QUIET_SECONDS) {
            self.auto_tier = auto_tier_after(self.auto_tier, stage, viewport);
        }
        tier_size(stage, self.auto_tier)
    }
}

/// ステージの上の欄の右に置く画質選択。幅は今の文字に合わせ、記号をすぐ右に並べる。
pub fn header_ui(ui: &mut Ui, area: Rect, theme: &Theme) {
    let current = selected_quality(ui.ctx());
    let label_width = text::width(ui.ctx(), current.label(), text::NORMAL, true);
    let width = label_width + 30.0;
    let height = 24.0;
    let rect = Rect::from_min_size(
        pos2(area.right() - 8.0 - width, area.center().y - height * 0.5),
        vec2(width, height),
    );
    let response = ui.interact(rect, egui::Id::unique("stage-quality"), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 3.0, theme.looks_transparent);
    }
    text::paint(
        ui.painter(),
        pos2(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        current.label(),
        text::NORMAL,
        true,
        theme.text_primary,
    );
    text::paint(
        ui.painter(),
        pos2(rect.right() - 8.0, rect.center().y - 1.0),
        Align2::RIGHT_CENTER,
        "▾",
        text::NORMAL,
        false,
        theme.text_primary,
    );

    let mut chosen = None;
    egui::Popup::menu(&response).show(|ui| {
        let width = Quality::ALL
            .iter()
            .map(|quality| text::width(ui.ctx(), quality.label(), text::NORMAL, true))
            .fold(0.0, f32::max)
            + 16.0;
        for quality in Quality::ALL {
            let bold = current == quality;
            let (row, response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(row, 3.0, theme.looks_transparent);
            }
            text::paint(
                ui.painter(),
                pos2(row.left() + 8.0, row.center().y),
                Align2::LEFT_CENTER,
                quality.label(),
                text::NORMAL,
                bold,
                if bold {
                    theme.looks_secondary
                } else {
                    theme.text_primary
                },
            );
            if response.clicked() {
                chosen = Some(quality);
            }
        }
    });
    if let Some(quality) = chosen {
        set_selected_quality(ui.ctx(), quality);
    }
}

const COMPOSITE_SHADER: &str = include_str!("stage_quality.wgsl");

struct StageTexture {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    size: [u32; 2],
}

/// 表示中のステージと、入れ替え中のもう1枚。完成するまでは古いほうを見せる。
pub struct StageSurface {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
    shown: Option<StageTexture>,
    spare: Option<StageTexture>,
}

impl StageSurface {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ez-app/stage-composite-shader"),
            source: wgpu::ShaderSource::Wgsl(COMPOSITE_SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ez-app/stage-composite-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ez-app/stage-composite-pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ez-app/stage-composite-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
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
            label: Some("ez-app/stage-composite-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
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
                    format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            format,
            layout,
            sampler,
            pipeline,
            shown: None,
            spare: None,
        }
    }

    fn create_texture(&self, device: &wgpu::Device, size: [u32; 2]) -> StageTexture {
        let size = [size[0].max(1), size[1].max(1)];
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ez-app/stage-texture"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ez-app/stage-composite-bind"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        StageTexture {
            _texture: texture,
            view,
            bind,
            size,
        }
    }

    pub fn shown_size(&self) -> Option<[u32; 2]> {
        self.shown.as_ref().map(|texture| texture.size)
    }

    /// `renderer` を `size` のテクスチャへ描く。戻り値は表示中のテクスチャへ直接描いたか。
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        renderer: &ez_render::Renderer,
    ) -> bool {
        let size = [size[0].max(1), size[1].max(1)];
        let in_place = self
            .shown
            .as_ref()
            .is_some_and(|texture| texture.size == size);
        if !in_place
            && !self
                .spare
                .as_ref()
                .is_some_and(|texture| texture.size == size)
        {
            self.spare = Some(self.create_texture(device, size));
        }
        let texture = if in_place {
            self.shown.as_ref().expect("shown texture")
        } else {
            self.spare.as_ref().expect("spare texture")
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ez-app/stage-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &texture.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.paint(&mut pass);
        }
        in_place
    }

    /// `draw` が終わったテクスチャを表示側にする。同じ大きさへ描いたときは何もしない。
    pub fn commit(&mut self, in_place: bool) {
        if !in_place {
            std::mem::swap(&mut self.shown, &mut self.spare);
        }
    }

    pub fn paint(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(texture) = &self.shown else {
            return;
        };
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &texture.bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_sizes_follow_the_project_aspect() {
        assert_eq!(tier_size([480, 360], 0), [480, 360]);
        assert_eq!(tier_size([480, 360], 3), [1920, 1440]);
        assert_eq!(tier_size([640, 360], 1), [960, 540]);
        assert_eq!(tier_size([320, 480], 2), [720, 1080]);
        assert_eq!(tier_size([1440, 1080], 2), [1440, 1080]);
    }

    #[test]
    fn auto_picks_the_smallest_covering_tier() {
        assert_eq!(auto_tier_after(0, [480, 360], [480, 360]), 0);
        assert_eq!(auto_tier_after(0, [480, 360], [481, 360]), 1);
        assert_eq!(auto_tier_after(1, [480, 360], [961, 720]), 2);
        assert_eq!(auto_tier_after(3, [480, 360], [4000, 3000]), 3);
    }

    #[test]
    fn auto_does_not_oscillate_at_tier_boundaries() {
        let current = auto_tier_after(1, [480, 360], [479, 359]);
        assert_eq!(current, 1, "少し小さくなっただけでは下げない");
        assert_eq!(auto_tier_after(1, [480, 360], [430, 320]), 0);
    }

    #[test]
    fn auto_can_drop_more_than_one_tier() {
        assert_eq!(auto_tier_after(3, [480, 360], [430, 320]), 0);
    }

    #[test]
    fn dragging_keeps_the_current_tier() {
        let mut control = QualityControl::default();
        let first = control.desired_size(Quality::Auto, [480, 360], [480, 360], false, 1.0);
        assert_eq!(first, [480, 360]);
        let dragging = control.desired_size(Quality::Auto, [480, 360], [960, 720], true, 1.05);
        assert_eq!(dragging, [480, 360]);
        let released = control.desired_size(Quality::Auto, [480, 360], [960, 720], false, 1.08);
        assert_eq!(released, [960, 720], "離したフレームで待たずに上げる");
    }

    #[test]
    fn manual_quality_ignores_the_display_size() {
        let mut control = QualityControl::default();
        assert_eq!(
            control.desired_size(Quality::Size1440, [480, 360], [100, 80], false, 0.0),
            [1440, 1080]
        );
    }
}
