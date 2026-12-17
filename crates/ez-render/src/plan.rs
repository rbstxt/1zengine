//! 同じ倍率帯で画面に入る部分をまとめ、実際の最大倍率で一度だけ描く。

use super::{Renderer, geom, raster, textured, warped};
use ez_core::{DrawCommand, DrawKind};
use std::collections::HashMap;

struct Picture {
    costume: u32,
    level: i16,
    rect: [f32; 4],
    scale: f32,
    weight: f64,
    size: [u32; 2],
    warp: bool,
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

pub(super) struct Plan {
    viewport: [u32; 2],
    slots: HashMap<(u32, i16, bool), u32>,
    pictures: Vec<Picture>,
    next: usize,
    ready: bool,
    rebind: bool,
    refresh: std::collections::VecDeque<usize>,
}

impl Plan {
    pub(super) fn refresh_costume(&mut self, costume: u32) {
        for (index, picture) in self.pictures.iter().enumerate() {
            if picture.costume == costume && index < self.next && !self.refresh.contains(&index) {
                self.refresh.push_back(index);
            }
        }
    }

    fn ready_to_use(&self) -> bool {
        self.ready && self.refresh.is_empty()
    }
}

/// 全区間の計画を、フレームごとに分けて作る途中状態。
pub struct PlanSession {
    viewport: [u32; 2],
    pictures: Vec<Picture>,
    ids: HashMap<(u32, i16, bool), usize>,
}

fn selection(
    c: &super::Costume,
    cmd: &DrawCommand,
    pixel: [f32; 2],
) -> Option<([f32; 4], f32, i16)> {
    if geom::discard(cmd, c.radius, pixel) || cmd.a[2] == 0. {
        return None;
    }
    let rect = visible(cmd, c.source.center, c.bounds)?;
    let [_, _, w, h] = c.bounds;
    let mut scale = cmd.a[2].abs() / 100. / pixel[0].min(pixel[1]);
    match c.image.as_ref()? {
        raster::Image::Bitmap(bw, bh) => scale = scale.min((*bw as f32 / w).max(*bh as f32 / h)),
        raster::Image::Svg(_) => (),
        raster::Image::Broken => return None,
    }
    Some((rect, scale, geom::mip_bucket(scale * 100., [1., 1.])))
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
    /// 計画の途中状態を作る。1フレームずつ `plan_frame` に渡し、最後に `finish_plan` を呼ぶ。
    pub fn begin_plan(&self, viewport: [u32; 2]) -> PlanSession {
        PlanSession {
            viewport,
            pictures: Vec::new(),
            ids: HashMap::new(),
        }
    }

    /// 計画へ 1 フレーム分の命令を足す。命令列は保持しない。
    pub fn plan_frame(&mut self, session: &mut PlanSession, commands: &[DrawCommand]) {
        let pixel = geom::pixel_stage(session.viewport);
        for &cmd in commands {
            if !textured(&cmd) {
                continue;
            }
            let Some(c) = self.costumes.get_mut(cmd.costume as usize) else {
                continue;
            };
            if cmd.is_transparent() || cmd.a[2] == 0. {
                continue;
            }
            c.open(&self.svg_options);
            let Some((mut rect, scale, level)) = selection(c, &cmd, pixel) else {
                continue;
            };
            let [x, y, w, h] = c.bounds;
            let screen_scale = cmd.a[2].abs() / 100. / pixel[0].min(pixel[1]);
            let area = (rect[2] - rect[0]) * (rect[3] - rect[1]) * screen_scale * screen_scale;
            let opacity = if cmd.kind == DrawKind::Tint as u32 {
                cmd.c[3]
            } else {
                1. - cmd.c[2] / 100.
            };
            let warp = warped(&cmd);
            if matches!(c.image, Some(raster::Image::Bitmap(..))) {
                rect = [x, y, x + w, y + h];
            } else if warp {
                let [l, t, r, b] = rect;
                let [mx, my, dx, dy] = geom::warped_bounds(
                    &cmd,
                    c.bounds,
                    [(l + r) * 0.5, (t + b) * 0.5, (r - l) * 0.5, (b - t) * 0.5],
                    c.source.size,
                );
                rect = [
                    (mx - dx).max(x),
                    (my - dy).max(y),
                    (mx + dx).min(x + w),
                    (my + dy).min(y + h),
                ];
            }
            let key = (cmd.costume, level, warp);
            let id = if let Some(&id) = session.ids.get(&key) {
                id
            } else {
                let id = session.pictures.len();
                session.pictures.push(Picture {
                    costume: cmd.costume,
                    level,
                    rect,
                    scale,
                    // 小さい絵を何枚も縮めても棚はほとんど空かない。
                    weight: 256. * 256.,
                    size: [0; 2],
                    warp,
                });
                session.ids.insert(key, id);
                id
            };
            let pic = &mut session.pictures[id];
            pic.scale = pic.scale.max(scale);
            pic.weight += f64::from(area * opacity.clamp(0., 1.));
            for i in 0..2 {
                pic.rect[i] = pic.rect[i].min(rect[i]);
                pic.rect[i + 2] = pic.rect[i + 2].max(rect[i + 2]);
            }
        }
    }

    /// 同じ画面寸法で再生するフレームを順に調べる。命令列は保持しない。
    /// prepare_pending が完了したら、描くたびに同じ命令を prepare_frame に渡す。
    /// 通常の prepare に戻ると計画を破棄する。
    pub fn plan(
        &mut self,
        device: &wgpu::Device,
        viewport: [u32; 2],
        frames: impl IntoIterator<Item = impl AsRef<[DrawCommand]>>,
    ) -> Result<(), &'static str> {
        let mut session = self.begin_plan(viewport);
        for commands in frames {
            self.plan_frame(&mut session, commands.as_ref());
        }
        self.finish_plan(device, session)
    }

    /// 分けて集めたフレームから、アトラスへ置く絵の一覧を確定する。
    pub fn finish_plan(
        &mut self,
        device: &wgpu::Device,
        session: PlanSession,
    ) -> Result<(), &'static str> {
        let viewport = session.viewport;
        let mut plan = Plan {
            viewport,
            slots: HashMap::new(),
            pictures: session.pictures,
            next: 0,
            ready: false,
            rebind: false,
            refresh: std::collections::VecDeque::new(),
        };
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
        let (layers, bordered) = loop {
            order.sort_unstable_by_key(|&i| {
                std::cmp::Reverse((plan.pictures[i].size[1], plan.pictures[i].size[0], i))
            });
            let layers = |bordered| {
                self.atlas
                    .planned_layers(bordered, order.iter().map(|&i| plan.pictures[i].size))
            };
            if self.mode == super::FillMode::Full
                && let Some(n) = layers(true)
            {
                break (n, true);
            }
            // 余白のために解像度を落とさない。
            if let Some(count) = layers(false) {
                break (count, false);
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
        for (slot, &id) in order.iter().enumerate() {
            let pic = &plan.pictures[id];
            plan.slots
                .insert((pic.costume, pic.level, pic.warp), slot as u32);
        }
        let mut pictures = plan.pictures.into_iter().map(Some).collect::<Vec<_>>();
        plan.pictures = order
            .into_iter()
            .map(|id| pictures[id].take().unwrap())
            .collect();
        self.atlas.reserve(device, layers);
        self.atlas.bordered = bordered;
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
        self.batches.clear();
        self.pages.clear();
        self.plan = Some(plan);
        Ok(())
    }

    /// 計画があって、入れ直しを待つ絵がないか。
    pub fn plan_needs_preparation(&self) -> bool {
        self.plan.as_ref().is_some_and(|plan| !plan.ready_to_use())
    }

    /// 計画どおりに描ける状態か。コスチュームの入れ直し中は false。
    pub fn plan_ready(&self) -> bool {
        self.plan.as_ref().is_some_and(|plan| plan.ready_to_use())
    }

    /// 1 枚ごとに残り時間を呼び出し側で判定する。全フレームを描けるときだけ true。
    pub fn prepare_pending(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut remaining: impl FnMut() -> bool,
    ) -> Result<bool, &'static str> {
        let mut sync = None;
        let mut worked = false;
        let mut complete = false;
        {
            let p = self.plan.as_mut().ok_or("計画がありません")?;
            while !p.ready
                && let Some(pic) = p.pictures.get(p.next)
            {
                if !remaining() {
                    break;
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
                let texture = self.atlas.texture().clone();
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
                p.rebind |= *self.atlas.texture() != texture;
                debug_assert_eq!(slot as usize, p.next);
                if pic.warp {
                    // 効果の座標系は切り抜く前のままにし、最後に参照位置だけを変換する。
                    let item = self.atlas.item_mut(slot);
                    let [l, t, bw, bh] = c.bounds;
                    item.center_size = [cx - l, cy - t, bw, bh];
                    item.crop = [(l - x) / w, (t - y) / h, bw / w, bh / h];
                    item.place[3] = 0x8000_0000;
                    if self.mode == super::FillMode::Full {
                        self.atlas.find_core(slot, &image);
                    }
                }
                self.created += 1;
                worked = true;
                p.next += 1;
            }
            if !p.ready && p.next == p.pictures.len() {
                p.ready = true;
                sync = Some((p.viewport, p.rebind));
            }
            while p.ready
                && let Some(&index) = p.refresh.front()
            {
                if !remaining() {
                    break;
                }
                let Some(pic) = p.pictures.get(index) else {
                    p.refresh.pop_front();
                    continue;
                };
                let (costume, level, rect, size, warp) =
                    (pic.costume, pic.level, pic.rect, pic.size, pic.warp);
                let c = &self.costumes[costume as usize];
                let [x, y, w, h] = rect;
                let [cx, cy] = c.source.center;
                let image = raster::rasterize(
                    &c.source,
                    c.image.as_ref().ok_or("素材がありません")?,
                    size[0],
                    size[1],
                    rect,
                )
                .ok_or("素材を描けません")?;
                let slot = *p
                    .slots
                    .get(&(costume, level, warp))
                    .ok_or("計画にない絵です")?;
                if !self
                    .atlas
                    .replace(queue, slot, costume, [cx - x, cy - y, w, h], &image)
                {
                    return Err("変わった絵を入れ直せません");
                }
                if warp {
                    let item = self.atlas.item_mut(slot);
                    let [l, t, bw, bh] = c.bounds;
                    item.center_size = [cx - l, cy - t, bw, bh];
                    item.crop = [(l - x) / w, (t - y) / h, bw / w, bh / h];
                    item.place[3] = 0x8000_0000;
                    if self.mode == super::FillMode::Full {
                        self.atlas.find_core(slot, &image);
                    }
                }
                self.created += 1;
                worked = true;
                p.refresh.pop_front();
            }
            complete = p.ready_to_use();
        }
        if sync.is_some() || worked {
            let (viewport, rebind) = sync.unwrap_or((self.viewport, false));
            self.sync_items(device, queue, viewport, rebind);
            let (used, capacity) = self.atlas.texels();
            self.stats = super::RenderStats {
                atlas_texels: used,
                atlas_capacity: capacity,
                ..Default::default()
            };
        }
        Ok(complete)
    }

    /// 計画に渡したフレームの命令を再び受け取り、次の paint 用に転送する。
    pub fn prepare_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        commands: &[DrawCommand],
    ) -> Result<(), &'static str> {
        let p = self
            .plan
            .as_ref()
            .filter(|p| p.ready)
            .ok_or("準備が終わっていません")?;
        let pixel = geom::pixel_stage(p.viewport);
        self.previous.clear();
        for &cmd in commands {
            if !textured(&cmd) {
                if !geom::discard(&cmd, 0., pixel) {
                    self.previous.push(cmd);
                }
                continue;
            }
            let Some(c) = self.costumes.get(cmd.costume as usize) else {
                continue;
            };
            let Some((_, _, level)) = selection(c, &cmd, pixel) else {
                continue;
            };
            let slot = *p
                .slots
                .get(&(cmd.costume, level, warped(&cmd)))
                .ok_or("計画にない絵です")?;
            self.previous.push(super::with_skin(
                DrawCommand {
                    costume: slot,
                    ..cmd
                },
                c.source.size,
            ));
        }
        let discarded = commands.len() - self.previous.len();
        if std::mem::size_of_val(self.previous.as_slice()) as u64 > device.limits().max_buffer_size
        {
            return Err("1フレームの命令がバッファーの上限を超えました");
        }
        std::mem::swap(&mut self.previous, &mut self.drawn);
        let skipped = self.upload_frame(device, queue);
        self.stats.received = commands.len() as u32;
        self.stats.discarded = (discarded + skipped) as u32;
        self.stats.draw_calls = self.range.len() as u32;
        Ok(())
    }

    /// 直前の描画面積。回転した画面と台形は外接矩形で近似する。
    #[cfg(feature = "measure-fill")]
    pub fn frame_fill(&self) -> [f64; 5] {
        let mut fill = [0.; 5];
        let Some(plan) = self.plan.as_ref().filter(|p| p.ready) else {
            return fill;
        };
        let [px, py] = geom::pixel_stage(plan.viewport);
        for batch in &self.batches {
            for cmd in &self.drawn[batch.instances.start as usize..batch.instances.end as usize] {
                if !textured(cmd) {
                    fill[0] += geom::primitive_fill(
                        cmd,
                        px.max(py),
                        batch.shader == super::fill::Shader::Band,
                    );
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
                    super::fill::Shader::Image
                        | super::fill::Shader::Solid
                        | super::fill::Shader::Bright
                ) {
                    cmd.b
                } else {
                    item.crop
                };
                if let Some([x, y, u, v]) =
                    visible(cmd, [cx, cy], [l * w, t * h, (r - l) * w, (b - t) * h])
                {
                    let scale = cmd.a[2] / 100.;
                    fill[batch.shader as usize] +=
                        f64::from(((u - x) * (v - y) * scale * scale / (480. * 360.)).min(1.));
                }
            }
        }
        fill
    }

    pub fn images_created(&self) -> u64 {
        self.created
    }
}
