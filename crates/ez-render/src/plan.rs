//! 同じ倍率帯で画面に入る部分をまとめ、実際の最大倍率で一度だけ描く。

use super::{CostumeSource, Renderer, geom, raster, textured, warped};
use ez_core::{DrawCommand, DrawKind};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// 描き終えた絵の使い回し。計画ごとに新しい Renderer を作っても共有する。
pub type RasterCache = Arc<Mutex<HashMap<RasterKey, Arc<raster::Decoded>>>>;

const MAX_RASTER_CACHE: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct RasterKey {
    ptr: usize,
    len: usize,
    format: u8,
    center: [u32; 2],
    size: [u32; 2],
    rect: [u32; 4],
    out: [u32; 2],
}

fn raster_key(source: &CostumeSource, rect: [f32; 4], out: [u32; 2]) -> RasterKey {
    RasterKey {
        ptr: Arc::as_ptr(&source.bytes) as *const u8 as usize,
        len: source.bytes.len(),
        format: match source.format {
            super::CostumeFormat::Svg => 0,
            super::CostumeFormat::Png => 1,
            super::CostumeFormat::Jpeg => 2,
        },
        center: source.center.map(f32::to_bits),
        size: source.size.map(f32::to_bits),
        rect: rect.map(f32::to_bits),
        out,
    }
}

fn same_source(a: &RasterKey, b: &RasterKey) -> bool {
    a.ptr == b.ptr
        && a.len == b.len
        && a.format == b.format
        && a.center == b.center
        && a.size == b.size
        && a.rect == b.rect
}

/// キャッシュにあれば再描画せず、必要解像度が下がっただけなら縮めて使う。
fn cached_rasterize(
    cache: &RasterCache,
    key: RasterKey,
    make: impl FnOnce() -> Option<raster::Decoded>,
) -> Option<Arc<raster::Decoded>> {
    let larger = {
        let guard = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(hit) = guard.get(&key) {
            return Some(Arc::clone(hit));
        }
        guard
            .iter()
            .filter(|(candidate, _)| {
                same_source(candidate, &key)
                    && candidate.out[0] >= key.out[0]
                    && candidate.out[1] >= key.out[1]
            })
            .min_by_key(|(candidate, _)| candidate.out[0] * candidate.out[1])
            .map(|(_, image)| Arc::clone(image))
    };
    if let Some(image) = larger {
        let shrunk = Arc::new(image.downscale(key.out[0], key.out[1]));
        if let Ok(mut guard) = cache.lock() {
            guard.insert(key, Arc::clone(&shrunk));
        }
        return Some(shrunk);
    }
    let decoded = Arc::new(make()?);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_RASTER_CACHE {
            guard.clear();
        }
        guard.insert(key, Arc::clone(&decoded));
    }
    Some(decoded)
}

fn rasterize_picture(
    costume: &super::Costume,
    cache: Option<&RasterCache>,
    rect: [f32; 4],
    size: [u32; 2],
) -> Option<Arc<raster::Decoded>> {
    let image = costume.image.as_ref()?;
    match cache {
        Some(cache) => cached_rasterize(cache, raster_key(&costume.source, rect, size), || {
            raster::rasterize(&costume.source, image, size[0], size[1], rect)
        }),
        None => Some(Arc::new(raster::rasterize(
            &costume.source,
            image,
            size[0],
            size[1],
            rect,
        )?)),
    }
}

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

const LEVEL_MIN: i16 = -6;
const LEVEL_COUNT: usize = 27;
const SLOTS_PER_COSTUME: usize = LEVEL_COUNT * 2;
const EMPTY_SLOT: u32 = u32::MAX;

#[inline]
fn slot_index(costume: u32, level: i16, warp: bool) -> usize {
    (costume as usize) * SLOTS_PER_COSTUME + ((level - LEVEL_MIN) as usize) * 2 + usize::from(warp)
}

#[derive(Clone, Copy)]
struct CostumeFast {
    radius: f32,
    max_scale: f32,
    ready: bool,
    center_inside: bool,
    skin_bits: [u32; 2],
}

pub(super) struct Plan {
    viewport: [u32; 2],
    slots: Vec<u32>,
    costumes: Vec<CostumeFast>,
    pictures: Vec<Picture>,
    scratch_batches: Vec<super::fill::Batch>,
    next: usize,
    ready: bool,
    rebind: bool,
    refresh: std::collections::VecDeque<usize>,
}

impl Plan {
    pub(super) fn update_costume(&mut self, index: usize, costume: &super::Costume) {
        self.refresh_costume(index as u32);
        if let Some(fast) = self.costumes.get_mut(index) {
            *fast = CostumeFast {
                radius: costume.radius,
                max_scale: costume.max_scale,
                ready: costume.ready,
                center_inside: costume.center_inside,
                skin_bits: costume.source.size.map(f32::to_bits),
            };
        }
    }

    fn refresh_costume(&mut self, costume: u32) {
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
    if !c.ready || cmd.a[2] == 0. || geom::discard(cmd, c.radius, pixel) {
        return None;
    }
    let rect = visible(cmd, c.source.center, c.bounds)?;
    let scale = (cmd.a[2].abs() / (100. * pixel[0].min(pixel[1]))).min(c.max_scale);
    Some((rect, scale, geom::mip_bucket_scale(scale)))
}

#[inline]
fn is_visible(cmd: &DrawCommand, c: &super::Costume) -> bool {
    let [px, py, size, _] = cmd.a;
    let size_abs = size.abs();
    if c.center_inside && px.abs() <= 239. && py.abs() <= 179. && (1e-3..=1e5).contains(&size_abs) {
        return true;
    }
    visible(cmd, c.source.center, c.bounds).is_some()
}

#[inline]
fn selection_level(
    c: &super::Costume,
    cmd: &DrawCommand,
    pixel: [f32; 2],
    scale_div: f32,
) -> Option<i16> {
    if !c.ready || cmd.a[2] == 0. || geom::discard(cmd, c.radius, pixel) {
        return None;
    }
    if !is_visible(cmd, c) {
        return None;
    }
    let scale = (cmd.a[2].abs() / scale_div).min(c.max_scale);
    Some(geom::mip_bucket_scale(scale))
}

fn visible(cmd: &DrawCommand, center: [f32; 2], bounds: [f32; 4]) -> Option<[f32; 4]> {
    let [x, y, w, h] = bounds;
    let [px, py, size, dir] = cmd.a;
    let (sn, cs) = if dir == 90. {
        (0., 1.)
    } else {
        (dir - 90.).to_radians().sin_cos()
    };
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
            slots: vec![EMPTY_SLOT; self.costumes.len() * SLOTS_PER_COSTUME],
            costumes: Vec::new(),
            pictures: session.pictures,
            scratch_batches: Vec::new(),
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
                return Err("The images do not fit in the atlas");
            };
            pic.reduce();
        };
        for (slot, &id) in order.iter().enumerate() {
            let pic = &plan.pictures[id];
            plan.slots[slot_index(pic.costume, pic.level, pic.warp)] = slot as u32;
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
        plan.costumes = self
            .costumes
            .iter()
            .map(|c| CostumeFast {
                radius: c.radius,
                max_scale: c.max_scale,
                ready: c.ready,
                center_inside: c.center_inside,
                skin_bits: c.source.size.map(f32::to_bits),
            })
            .collect();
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
        let complete: bool;
        {
            let p = self.plan.as_mut().ok_or("There is no render plan")?;
            while !p.ready
                && let Some(pic) = p.pictures.get(p.next)
            {
                if !remaining() {
                    break;
                }
                let c = &self.costumes[pic.costume as usize];
                let [x, y, w, h] = pic.rect;
                let [cx, cy] = c.source.center;
                let image = rasterize_picture(c, self.raster_cache.as_ref(), pic.rect, pic.size)
                    .ok_or("Could not draw a costume")?;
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
                    .ok_or("An image does not fit in the atlas")?;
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
                let image = rasterize_picture(c, self.raster_cache.as_ref(), rect, size)
                    .ok_or("Could not draw a costume")?;
                let slot = *p
                    .slots
                    .get(slot_index(costume, level, warp))
                    .filter(|&&slot| slot != EMPTY_SLOT)
                    .ok_or("An image is missing from the render plan")?;
                if !self
                    .atlas
                    .replace(queue, slot, costume, [cx - x, cy - y, w, h], &image)
                {
                    return Err("Could not replace a changed image");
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
            .as_mut()
            .filter(|p| p.ready)
            .ok_or("The render plan is not ready")?;
        let pixel = geom::pixel_stage(p.viewport);
        let px_max = pixel[0].max(pixel[1]);
        let min_reach_mul = 6.0 * px_max;
        let scale_div = 100. * pixel[0].min(pixel[1]);
        let slots = &p.slots;
        let fast = &p.costumes;
        let batches = &mut p.scratch_batches;
        let costumes = &self.costumes;
        let atlas = &self.atlas;
        let items = atlas.items();
        let bordered = atlas.bordered;
        let mode = self.mode;

        self.compiled.clear();
        self.compiled.reserve(commands.len());
        batches.clear();

        let mut accepted = 0usize;
        let mut skipped = 0usize;
        let mut fallback = false;
        let mut cur_shader: Option<super::fill::Shader> = None;
        let mut cur_start = 0u32;
        let mut prev_img_start: Option<u32> = None;

        const COSTUME: u32 = DrawKind::Costume as u32;
        const SHAPE: u32 = DrawKind::Shape as u32;
        const ARC: u32 = DrawKind::Arc as u32;

        for cmd in commands {
            let mut out_cmd = if !textured(cmd) {
                if geom::discard(cmd, 0., pixel) {
                    continue;
                }
                *cmd
            } else {
                let idx = cmd.costume as usize;
                let Some(&cf) = fast.get(idx) else {
                    continue;
                };
                if !cf.ready || cmd.is_transparent() || !geom::finite(cmd) {
                    continue;
                }
                let size_abs = cmd.a[2].abs();
                let level = if cf.center_inside
                    && cmd.a[0].abs() <= 239.
                    && cmd.a[1].abs() <= 179.
                    && (1e-3..=1e5).contains(&size_abs)
                    && size_abs * cf.radius >= min_reach_mul
                {
                    geom::mip_bucket_scale((size_abs / scale_div).min(cf.max_scale))
                } else {
                    let Some(level) = selection_level(&costumes[idx], cmd, pixel, scale_div) else {
                        continue;
                    };
                    level
                };
                let slot = *slots
                    .get(slot_index(cmd.costume, level, warped(cmd)))
                    .filter(|&&s| s != EMPTY_SLOT)
                    .ok_or("An image is missing from the render plan")?;
                let mut out = DrawCommand {
                    costume: slot,
                    ..*cmd
                };
                if out.kind == COSTUME && out.b[3] != 0. {
                    [out.block, out.reserved] = cf.skin_bits;
                }
                out
            };

            accepted += 1;
            if mode == super::FillMode::Original {
                self.compiled.push(out_cmd);
                continue;
            }

            let mut index = self.compiled.len() as u32;
            let mut shader = super::fill::Shader::General;
            let mut next_is_bright = false;
            match out_cmd.kind {
                COSTUME => {
                    if out_cmd.b == [0.; 4] && out_cmd.c[0] == 0. {
                        let coverage = atlas.coverage(out_cmd.costume);
                        let item = &items[out_cmd.costume as usize];
                        if let Some(opaque) = coverage.opaque
                            && super::fill::covers_opaque(&out_cmd, item.center_size, opaque)
                        {
                            skipped = accepted - 1;
                            self.compiled.clear();
                            batches.clear();
                            cur_shader = None;
                            cur_start = 0;
                            prev_img_start = None;
                            index = 0;
                        }
                        if out_cmd.c[1] == 0. {
                            out_cmd.b = item.crop;
                            if let Some(color) = coverage.solid {
                                shader = super::fill::Shader::Solid;
                                let alpha = 1. - (out_cmd.c[2] * 0.01).clamp(0., 1.);
                                out_cmd.c = color.map(|v| f32::from(v) / 255. * alpha);
                            } else if out_cmd.a[3] == 90. && coverage.strips.len() > 1 {
                                fallback = true;
                                break;
                            } else {
                                shader = super::fill::Shader::Image;
                            }
                        } else {
                            shader = super::fill::Shader::Bright;
                            next_is_bright = true;
                            out_cmd.b = item.crop;
                        }
                    } else if super::fill::fish(&out_cmd) {
                        fallback = true;
                        break;
                    }
                }
                SHAPE => shader = super::fill::Shader::Band,
                ARC if (out_cmd.b[1] - out_cmd.b[0]).abs() >= 360. => {
                    shader = super::fill::Shader::Band;
                }
                _ => {}
            }

            // bordered 時に直前の Image の次が Bright なら、直前の Image を Bright へ昇格する。
            if bordered
                && next_is_bright
                && let Some(img_start) = prev_img_start.take()
            {
                if cur_start < img_start {
                    batches.push(super::fill::Batch {
                        shader: super::fill::Shader::Image,
                        instances: cur_start..img_start,
                    });
                    cur_start = img_start;
                } else if let Some(prev_batch) =
                    batches.pop_if(|b| b.shader == super::fill::Shader::Bright)
                {
                    cur_start = prev_batch.instances.start;
                }
                cur_shader = Some(super::fill::Shader::Bright);
            }

            prev_img_start = if bordered && shader == super::fill::Shader::Image {
                Some(index)
            } else {
                None
            };

            self.compiled.push(out_cmd);
            if let Some(prev) = cur_shader {
                if prev != shader {
                    batches.push(super::fill::Batch {
                        shader: prev,
                        instances: cur_start..index,
                    });
                    cur_shader = Some(shader);
                    cur_start = index;
                }
            } else {
                cur_shader = Some(shader);
                cur_start = index;
            }
        }

        if fallback {
            return self.prepare_frame_fallback(device, queue, commands);
        }

        if (accepted * size_of::<DrawCommand>()) as u64 > self.max_buffer_size {
            return Err("One frame has too many draw commands");
        }
        if mode == super::FillMode::Original {
            if !self.compiled.is_empty() {
                batches.push(super::fill::Batch {
                    shader: super::fill::Shader::General,
                    instances: 0..self.compiled.len() as u32,
                });
            }
        } else if let Some(shader) = cur_shader {
            batches.push(super::fill::Batch {
                shader,
                instances: cur_start..self.compiled.len() as u32,
            });
        }

        let discarded = commands.len() - accepted;
        std::mem::swap(&mut self.batches, batches);
        std::mem::swap(&mut self.drawn, &mut self.compiled);
        self.range = 0..self.batches.len() as u32;
        let bytes: &[u8] = bytemuck::cast_slice(&self.drawn);
        let resized = bytes.len() as u64 > self.instances.size();
        if resized {
            self.instances = super::instance_buffer(device, self.drawn.len().next_power_of_two());
        }
        let prev_bytes: &[u8] = bytemuck::cast_slice(&self.compiled);
        if !bytes.is_empty() && (resized || prev_bytes != bytes) {
            queue.write_buffer(&self.instances, 0, bytes);
        }
        self.stats.received = commands.len() as u32;
        self.stats.discarded = (discarded + skipped) as u32;
        self.stats.draw_calls = self.range.len() as u32;
        Ok(())
    }

    pub(super) fn prepare_frame_fallback(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        commands: &[DrawCommand],
    ) -> Result<(), &'static str> {
        let p = self
            .plan
            .as_ref()
            .filter(|p| p.ready)
            .ok_or("The render plan is not ready")?;
        let pixel = geom::pixel_stage(p.viewport);
        let scale_div = 100. * pixel[0].min(pixel[1]);
        self.previous.clear();
        self.previous.reserve(commands.len());
        let slots = &p.slots;
        let costumes = &self.costumes;
        for cmd in commands {
            if !textured(cmd) {
                if !geom::discard(cmd, 0., pixel) {
                    self.previous.push(*cmd);
                }
                continue;
            }
            let Some(c) = costumes.get(cmd.costume as usize) else {
                continue;
            };
            let Some(level) = selection_level(c, cmd, pixel, scale_div) else {
                continue;
            };
            let slot = *slots
                .get(slot_index(cmd.costume, level, warped(cmd)))
                .filter(|&&s| s != EMPTY_SLOT)
                .ok_or("An image is missing from the render plan")?;
            self.previous.push(super::with_skin(
                DrawCommand {
                    costume: slot,
                    ..*cmd
                },
                c.source.size,
            ));
        }
        let discarded = commands.len() - self.previous.len();
        if std::mem::size_of_val(self.previous.as_slice()) as u64 > self.max_buffer_size {
            return Err("One frame has too many draw commands");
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn decoded(width: u32, height: u32) -> raster::Decoded {
        raster::Decoded {
            width,
            height,
            premul: vec![255; (width * height * 4) as usize],
        }
    }

    #[test]
    fn cached_pictures_are_not_rasterized_again() {
        let cache: RasterCache = Arc::new(Mutex::new(HashMap::new()));
        let calls = Cell::new(0usize);
        let key = RasterKey {
            ptr: 1,
            len: 10,
            format: 0,
            center: [0; 2],
            size: [0; 2],
            rect: [0; 4],
            out: [8, 8],
        };
        let first = cached_rasterize(&cache, key, || {
            calls.set(calls.get() + 1);
            Some(decoded(8, 8))
        })
        .expect("first");
        assert_eq!((first.width, first.height), (8, 8));
        // 編集1回分。同内容・同解像度なら再描画は起きない。
        let again = cached_rasterize(&cache, key, || {
            calls.set(calls.get() + 1);
            Some(decoded(8, 8))
        })
        .expect("again");
        assert_eq!(calls.get(), 1);
        assert!(Arc::ptr_eq(&first, &again));
        // 解像度が下がっただけなら縮めて使い、再描画しない。
        let smaller_key = RasterKey { out: [4, 4], ..key };
        let smaller = cached_rasterize(&cache, smaller_key, || {
            calls.set(calls.get() + 1);
            Some(decoded(4, 4))
        })
        .expect("smaller");
        assert_eq!((smaller.width, smaller.height), (4, 4));
        assert_eq!(calls.get(), 1);
        // 中身が変われば作り直す。
        let changed_key = RasterKey { ptr: 2, ..key };
        let _ = cached_rasterize(&cache, changed_key, || {
            calls.set(calls.get() + 1);
            Some(decoded(8, 8))
        })
        .expect("changed");
        assert_eq!(calls.get(), 2);
    }
}
