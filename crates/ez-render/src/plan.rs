//! 同じ倍率帯で画面に入る部分をまとめ、実際の最大倍率で一度だけ描く。

use super::{Renderer, geom, raster, textured, warped};
use ez_core::{DrawCommand, DrawKind};
use std::collections::HashMap;
use std::ops::Range;

struct Picture {
    costume: u32,
    level: i16,
    rect: [f32; 4],
    scale: f32,
    weight: f64,
    size: [u32; 2],
    skin: Option<[u32; 2]>,
}

impl Picture {
    fn texels(&self) -> u32 {
        self.size[0] * self.size[1]
    }

    fn reduce(&mut self) {
        self.size = self.size.map(|n| (n / 2).max(1));
        self.weight *= 2.;
    }
}

struct Frame {
    range: Range<u32>,
    received: u32,
    discarded: u32,
}

pub(super) struct Plan {
    viewport: [u32; 2],
    frames: Vec<Frame>,
    commands: Vec<DrawCommand>,
    pictures: Vec<Picture>,
    next: usize,
    ready: bool,
    #[cfg(feature = "measure-fill")]
    fill: [f64; 5],
}

fn visible(cmd: &DrawCommand, center: [f32; 2], bounds: [f32; 4]) -> Option<[f32; 4]> {
    let [x, y, w, h] = bounds;
    let [px, py, size, dir] = cmd.a;
    let (sn, cs) = (dir - 90.).to_radians().sin_cos();
    let inv = 100. / size;
    let mx = center[0] - (cs * px - sn * py) * inv;
    let my = center[1] + (sn * px + cs * py) * inv;
    let dx = (240. * cs.abs() + 180. * sn.abs()) * inv.abs();
    let dy = (240. * sn.abs() + 180. * cs.abs()) * inv.abs();
    let l = (mx - dx).max(x);
    let t = (my - dy).max(y);
    let r = (mx + dx).min(x + w);
    let b = (my + dy).min(y + h);
    (r > l && b > t).then_some([l, t, r, b])
}

impl Renderer {
    /// 同じ画面寸法で再生する全フレームを登録する。通常の prepare に戻ると計画を破棄する。
    pub fn plan<'a>(
        &mut self,
        device: &wgpu::Device,
        viewport: [u32; 2],
        frames: impl IntoIterator<Item = &'a [DrawCommand]>,
    ) -> Result<(), &'static str> {
        let pixel = geom::pixel_stage(viewport);
        let mut plan = Plan {
            viewport,
            frames: Vec::new(),
            commands: Vec::new(),
            pictures: Vec::new(),
            next: 0,
            ready: false,
            #[cfg(feature = "measure-fill")]
            fill: [0.; 5],
        };
        let mut ids = HashMap::new();
        for commands in frames {
            let start = plan.commands.len() as u32;
            for &cmd in commands {
                if !textured(&cmd) {
                    if !geom::discard(&cmd, 0., pixel) {
                        plan.commands.push(cmd);
                    }
                    continue;
                }
                let Some(c) = self.costumes.get_mut(cmd.costume as usize) else {
                    continue;
                };
                if cmd.is_transparent() || cmd.a[2] == 0. {
                    continue;
                }
                c.open(&self.fonts);
                if geom::discard(&cmd, c.radius, pixel) {
                    continue;
                }
                let Some(mut rect) = visible(&cmd, c.source.center, c.bounds) else {
                    continue;
                };
                let [x, y, w, h] = c.bounds;
                let mut scale = cmd.a[2].abs() / 100. / pixel[0].min(pixel[1]);
                let area = (rect[2] - rect[0]) * (rect[3] - rect[1]) * scale * scale;
                let opacity = if cmd.kind == DrawKind::Tint as u32 {
                    cmd.c[3]
                } else {
                    1. - cmd.c[2] / 100.
                };
                let bitmap = match c.image.as_ref() {
                    Some(raster::Image::Bitmap(bw, bh)) => {
                        scale = scale.min((*bw as f32 / w).max(*bh as f32 / h));
                        true
                    }
                    Some(raster::Image::Svg(_)) => false,
                    _ => continue,
                };
                let level = geom::mip_bucket(scale * 100., [1., 1.]);
                let skin = warped(&cmd).then(|| {
                    let fit = 2f32.powi(level.into()).min(2048. / w.max(h));
                    [w, h].map(|n| (n * fit).round().max(1.) as u32)
                });
                if bitmap {
                    rect = [x, y, x + w, y + h];
                } else if let Some(skin) = skin {
                    let [l, t, r, b] = rect;
                    let [mx, my, dx, dy] = geom::warped_bounds(
                        &cmd,
                        c.bounds,
                        [(l + r) * 0.5, (t + b) * 0.5, (r - l) * 0.5, (b - t) * 0.5],
                        skin,
                    );
                    rect = [
                        (mx - dx).max(x),
                        (my - dy).max(y),
                        (mx + dx).min(x + w),
                        (my + dy).min(y + h),
                    ];
                }
                let id = *ids.entry((cmd.costume, level, skin)).or_insert_with(|| {
                    plan.pictures.push(Picture {
                        costume: cmd.costume,
                        level,
                        rect,
                        scale,
                        // 小さい絵を何枚も縮めても棚はほとんど空かない。
                        weight: 256. * 256.,
                        size: [0; 2],
                        skin,
                    });
                    plan.pictures.len() - 1
                });
                let pic = &mut plan.pictures[id];
                pic.scale = pic.scale.max(scale);
                pic.weight += f64::from(area * opacity.clamp(0., 1.));
                for i in 0..2 {
                    pic.rect[i] = pic.rect[i].min(rect[i]);
                    pic.rect[i + 2] = pic.rect[i + 2].max(rect[i + 2]);
                }
                plan.commands.push(DrawCommand {
                    costume: id as u32,
                    ..cmd
                });
            }
            plan.frames.push(Frame {
                range: start..plan.commands.len() as u32,
                discarded: commands.len() as u32 - (plan.commands.len() as u32 - start),
                received: commands.len() as u32,
            });
        }
        if std::mem::size_of_val(plan.commands.as_slice()) as u64 > device.limits().max_buffer_size
        {
            return Err("全フレームの命令がバッファーの上限を超えました");
        }
        for pic in &mut plan.pictures {
            let c = &self.costumes[pic.costume as usize];
            let [x, y, w, h] = c.bounds;
            let [l, t, r, b] = pic.rect;
            let pad = 1. / pic.scale;
            let left = (l - pad).max(x);
            let top = (t - pad).max(y);
            let width = (r + pad).min(x + w) - left;
            let height = (b + pad).min(y + h) - top;
            pic.rect = [left, top, width, height];
            let mut limit = self.atlas.side();
            if c.image.as_ref().is_some_and(raster::soft_gradient) {
                limit = limit.min(512);
            }
            pic.size =
                [width, height].map(|n| (n * pic.scale).ceil().clamp(1., limit as f32) as u32);
        }
        // 棚に入ることまで確認する。節約できる画素あたりの表示面積と不透明度が小さい順に下げる。
        let mut order: Vec<_> = (0..plan.pictures.len()).collect();
        let layers = loop {
            order.sort_unstable_by_key(|&i| {
                std::cmp::Reverse((plan.pictures[i].size[1], plan.pictures[i].size[0], i))
            });
            if let Some(count) = self
                .atlas
                .planned_layers(order.iter().map(|&i| plan.pictures[i].size))
            {
                break count;
            }
            let cost = |p: &Picture| p.weight / f64::from(p.texels());
            let Some(pic) = plan
                .pictures
                .iter_mut()
                .filter(|p| p.texels() > 1)
                .min_by(|a, b| cost(a).total_cmp(&cost(b)))
            else {
                return Err("絵がアトラスに入りません");
            };
            pic.reduce();
        };
        let mut slots = vec![0; order.len()];
        for (slot, &id) in order.iter().enumerate() {
            slots[id] = slot as u32;
        }
        for cmd in &mut plan.commands {
            if textured(cmd) {
                cmd.costume = slots[cmd.costume as usize];
            }
        }
        let mut pictures = plan.pictures.into_iter().map(Some).collect::<Vec<_>>();
        plan.pictures = order
            .into_iter()
            .map(|id| pictures[id].take().unwrap())
            .collect();
        self.atlas.reserve(device, layers);
        self.bind = super::bind_group(
            device,
            &self.layout,
            &self.uniform,
            self.atlas.texture(),
            &self.sampler,
            &self.items,
        );
        self.range = 0..0;
        self.drawn.clear();
        self.pages.clear();
        self.plan = Some(plan);
        Ok(())
    }

    /// 1 枚ごとに残り時間を呼び出し側で判定する。全フレームを描けるときだけ true。
    pub fn prepare_pending(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut remaining: impl FnMut() -> bool,
    ) -> Result<bool, &'static str> {
        let p = self.plan.as_mut().ok_or("計画がありません")?;
        if p.ready {
            return Ok(true);
        }
        while let Some(pic) = p.pictures.get(p.next) {
            if !remaining() {
                return Ok(false);
            }
            let c = &self.costumes[pic.costume as usize];
            let [x, y, w, h] = pic.rect;
            let [cx, cy] = c.source.center;
            let image = raster::rasterize(
                &c.source,
                c.image.as_ref().ok_or("素材がありません")?,
                pic.size[0],
                pic.size[1],
                pic.rect,
            )
            .ok_or("素材を描けません")?;
            let slot = self
                .atlas
                .insert(
                    device,
                    queue,
                    pic.costume,
                    (pic.level, None),
                    [cx - x, cy - y, w, h],
                    &image,
                )
                .ok_or("絵が入りません")?;
            debug_assert_eq!(slot as usize, p.next);
            if let Some([sw, sh]) = pic.skin {
                // 効果の座標系は切り抜く前のままにし、最後に参照位置だけを変換する。
                let item = self.atlas.item_mut(slot);
                let [l, t, bw, bh] = c.bounds;
                item.center_size = [cx - l, cy - t, bw, bh];
                item.crop = [(l - x) / w, (t - y) / h, bw / w, bh / h];
                item.place[3] = 0x8000_0000 | (sw << 16) | sh;
                if self.mode == super::FillMode::Full {
                    self.atlas.find_core(slot, &image);
                }
            }
            self.created += 1;
            p.next += 1;
        }
        self.batches.clear();
        let mut output = Vec::with_capacity(p.commands.len());
        let mut extra = (device.limits().max_buffer_size as usize / 64)
            .saturating_sub(p.commands.len())
            .min(p.commands.len());
        for frame in &mut p.frames {
            let start = self.batches.len() as u32;
            let input = &p.commands[frame.range.start as usize..frame.range.end as usize];
            frame.discarded += super::fill::compile(
                self.mode,
                &self.atlas,
                input,
                &mut output,
                &mut self.batches,
                &mut extra,
            ) as u32;
            frame.range = start..self.batches.len() as u32;
        }
        #[cfg(feature = "measure-fill")]
        for batch in &self.batches {
            for cmd in &output[batch.instances.start as usize..batch.instances.end as usize] {
                if !textured(cmd) {
                    continue;
                }
                let item = self.atlas.items()[cmd.costume as usize];
                let [cx, cy, w, h] = item.center_size;
                let [l, t, r, b] = if batch.shader == super::fill::Shader::Fish {
                    if cmd.c[3] > 0. {
                        let [u, v] = [cmd.b[2], cmd.b[3]];
                        let [x, y] = [cmd.c[0], cmd.c[1]];
                        let a = cmd.c[3] / u.hypot(v);
                        let b = cmd.c[3] / x.hypot(y);
                        [
                            u.min(x).min(u * a).min(x * b),
                            v.min(y).min(v * a).min(y * b),
                            u.max(x).max(u * a).max(x * b),
                            v.max(y).max(v * a).max(y * b),
                        ]
                        .map(|n| n * 0.5 + 0.5)
                    } else {
                        [0., 0., 1., 1.]
                    }
                } else if batch.shader == super::fill::Shader::General && warped(cmd) {
                    [0., 0., 1., 1.]
                } else if matches!(
                    batch.shader,
                    super::fill::Shader::Image | super::fill::Shader::Solid
                ) {
                    cmd.b
                } else {
                    item.crop
                };
                if let Some([x, y, u, v]) =
                    visible(cmd, [cx, cy], [l * w, t * h, (r - l) * w, (b - t) * h])
                {
                    let scale = cmd.a[2] / 100.;
                    p.fill[batch.shader as usize] +=
                        f64::from(((u - x) * (v - y) * scale * scale / (480. * 360.)).min(1.));
                }
            }
        }
        p.commands = output;
        if !p.commands.is_empty() {
            self.instances = instance_buffer_for_plan(device, &p.commands);
        }
        p.commands = Vec::new();
        p.pictures = Vec::new();
        p.ready = true;
        let viewport = p.viewport;
        self.sync_items(device, queue, viewport, false);
        let (used, capacity) = self.atlas.texels();
        self.stats = super::RenderStats {
            atlas_texels: used,
            atlas_capacity: capacity,
            ..Default::default()
        };
        Ok(true)
    }

    /// 準備済みの命令の範囲を選ぶ。続けて paint を呼ぶ。
    pub fn select_frame(&mut self, index: usize) -> Result<(), &'static str> {
        let p = self
            .plan
            .as_ref()
            .filter(|p| p.ready)
            .ok_or("準備が終わっていません")?;
        let f = p.frames.get(index).ok_or("フレームがありません")?;
        self.range = f.range.clone();
        self.stats.received = f.received;
        self.stats.discarded = f.discarded;
        self.stats.draw_calls = self.range.len() as u32;
        Ok(())
    }

    /// 計画中の画像の塗り面積。画面を画像座標の外接矩形で近似する。
    #[cfg(feature = "measure-fill")]
    pub fn mean_fill(&self) -> [f64; 5] {
        self.plan.as_ref().map_or([0.; 5], |p| {
            p.fill.map(|n| n / p.frames.len().max(1) as f64)
        })
    }

    pub fn images_created(&self) -> u64 {
        self.created
    }
}

fn instance_buffer_for_plan(device: &wgpu::Device, commands: &[DrawCommand]) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("ez-render/plan"),
        contents: bytemuck::cast_slice(commands),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    })
}
