//! コスチュームをテクスチャ配列へ詰める。
//!
//! 1 層の一辺は 2048（端末の上限がそれ未満ならその値）、層数は 4 まで。
//! 入り切らないフレームだけ配列を増やし、その数だけ draw call を分ける。

use crate::raster::Decoded;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct AtlasItem {
    /// x = 層。載っていなければ `u32::MAX`。y = 幅、z = 高さ、w = 1 なら有効。
    pub meta: [u32; 4],
    /// xy = 配列内の原点、zw = 配列の一辺。
    pub origin_atlas: [f32; 4],
    /// xy = 回転中心、zw = 等倍の大きさ。どちらもステージ座標。
    pub center_size: [f32; 4],
}

impl AtlasItem {
    pub fn empty() -> Self {
        Self {
            meta: [u32::MAX, 0, 0, 0],
            origin_atlas: [0.0, 0.0, 1.0, 1.0],
            center_size: [0.0, 0.0, 0.0, 0.0],
        }
    }
}

const _: () = assert!(std::mem::size_of::<AtlasItem>() == 48);

pub struct Demand {
    pub costume: u32,
    pub mip: i16,
    pub preload: bool,
}

pub struct UploadCtx<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub layout: &'a wgpu::BindGroupLayout,
    pub uniform: &'a wgpu::Buffer,
    pub storage: &'a wgpu::Buffer,
    pub sampler: &'a wgpu::Sampler,
    pub epoch: u64,
}

struct Shelf {
    y: u32,
    h: u32,
    x: u32,
}

struct PackLayer {
    shelves: Vec<Shelf>,
    used_y: u32,
}

struct Hole {
    group: usize,
    layer: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

struct GpuGroup {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    layers: Vec<PackLayer>,
    bind_epoch: u64,
}

pub struct Slot {
    pub costume: u32,
    pub mip: i16,
    pub group: usize,
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Default for Atlas {
    fn default() -> Self {
        Self {
            groups: Vec::new(),
            slots: Vec::new(),
            holes: Vec::new(),
            pad: Vec::new(),
            size: 1,
            layer_count: 1,
        }
    }
}

pub struct Atlas {
    groups: Vec<GpuGroup>,
    slots: Vec<Slot>,
    holes: Vec<Hole>,
    pad: Vec<u8>,
    size: u32,
    layer_count: u32,
}

impl Atlas {
    pub fn new(ctx: &UploadCtx<'_>) -> Self {
        let max_dim = ctx
            .device
            .limits()
            .max_texture_dimension_2d
            .min(8192)
            .max(1);
        let size = if max_dim >= 2048 { 2048 } else { max_dim };
        let layer_count = ctx.device.limits().max_texture_array_layers.min(4).max(1);
        let mut atlas = Self {
            groups: Vec::new(),
            slots: Vec::new(),
            holes: Vec::new(),
            pad: Vec::new(),
            size,
            layer_count,
        };
        atlas.add_group(ctx);
        atlas
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    /// 素材の中身が変わったので、詰め直しにする。テクスチャ配列自体は残す。
    pub fn invalidate(&mut self) {
        self.slots.clear();
        self.holes.clear();
        for group in &mut self.groups {
            for layer in &mut group.layers {
                layer.shelves.clear();
                layer.used_y = 0;
            }
        }
        self.groups.truncate(1);
    }

    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    pub fn bind(&self, group: usize) -> Option<&wgpu::BindGroup> {
        self.groups.get(group).map(|group| &group.bind)
    }

    pub fn texels(&self) -> (u64, u64) {
        let used = self
            .slots
            .iter()
            .map(|slot| u64::from(slot.w) * u64::from(slot.h))
            .sum();
        let capacity = self.groups.len() as u64
            * u64::from(self.size)
            * u64::from(self.size)
            * u64::from(self.layer_count);
        (used, capacity)
    }

    pub fn refresh_binds(&mut self, ctx: &UploadCtx<'_>) {
        for index in 0..self.groups.len() {
            if self.groups[index].bind_epoch != ctx.epoch {
                self.rebind(ctx, index);
            }
        }
    }

    pub fn sync<F>(&mut self, ctx: &UploadCtx<'_>, demands: &[Demand], mut image_of: F)
    where
        F: FnMut(u32, i16) -> Option<Decoded>,
    {
        let required = demands
            .iter()
            .filter(|demand| !demand.preload)
            .map(|demand| (demand.costume, demand.mip))
            .collect::<Vec<_>>();
        let preloads = demands
            .iter()
            .filter(|demand| demand.preload)
            .map(|demand| (demand.costume, demand.mip))
            .collect::<Vec<_>>();
        self.retain(&required, &preloads);
        if !self.place_all(ctx, &required, &mut image_of, true) {
            self.drop_extras(&required);
            if !self.place_all(ctx, &required, &mut image_of, true) {
                self.defrag(ctx, &required, &mut image_of);
            }
        }
        for (costume, mip) in preloads {
            if self.satisfied(costume, mip) {
                continue;
            }
            let Some(image) = image_of(costume, mip) else {
                continue;
            };
            let _ = self.try_place(ctx, costume, mip, &image);
        }
        self.pop_empty_tail();
        self.refresh_binds(ctx);
    }

    fn retain(&mut self, required: &[(u32, i16)], preloads: &[(u32, i16)]) {
        let old = std::mem::take(&mut self.slots);
        for slot in old {
            if let Some((_, mip)) = required.iter().find(|(id, _)| *id == slot.costume) {
                if slot.mip >= *mip {
                    self.slots.push(slot);
                    continue;
                }
            } else if let Some((_, mip)) = preloads.iter().find(|(id, _)| *id == slot.costume) {
                if slot.mip >= *mip {
                    self.slots.push(slot);
                    continue;
                }
            }
            self.holes.push(slot_hole(&slot));
        }
    }

    fn drop_extras(&mut self, required: &[(u32, i16)]) {
        let old = std::mem::take(&mut self.slots);
        for slot in old {
            if required
                .iter()
                .any(|(id, mip)| *id == slot.costume && slot.mip >= *mip)
            {
                self.slots.push(slot);
            } else {
                self.holes.push(slot_hole(&slot));
            }
        }
    }

    fn place_all<F>(
        &mut self,
        ctx: &UploadCtx<'_>,
        required: &[(u32, i16)],
        image_of: &mut F,
        allow_fail: bool,
    ) -> bool
    where
        F: FnMut(u32, i16) -> Option<Decoded>,
    {
        for &(costume, mip) in required {
            if self.satisfied(costume, mip) {
                continue;
            }
            let Some(image) = image_of(costume, mip) else {
                continue;
            };
            if !self.try_place(ctx, costume, mip, &image) && allow_fail {
                return false;
            }
        }
        true
    }

    fn defrag<F>(&mut self, ctx: &UploadCtx<'_>, required: &[(u32, i16)], image_of: &mut F)
    where
        F: FnMut(u32, i16) -> Option<Decoded>,
    {
        self.slots.clear();
        self.holes.clear();
        for group in &mut self.groups {
            for layer in &mut group.layers {
                layer.shelves.clear();
                layer.used_y = 0;
            }
        }
        let mut images = Vec::new();
        for &(costume, mip) in required {
            if let Some(image) = image_of(costume, mip) {
                images.push((costume, mip, image));
            }
        }
        images.sort_by_key(|(_, _, image)| std::cmp::Reverse(image.width.max(image.height)));
        for (costume, mip, image) in images {
            if self.try_place(ctx, costume, mip, &image) {
                continue;
            }
            self.add_group(ctx);
            let _ = self.try_place(ctx, costume, mip, &image);
        }
    }

    fn satisfied(&self, costume: u32, mip: i16) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.costume == costume && slot.mip >= mip)
    }

    fn try_place(&mut self, ctx: &UploadCtx<'_>, costume: u32, mip: i16, image: &Decoded) -> bool {
        let w = image.width;
        let h = image.height;
        if w == 0
            || h == 0
            || w > self.size
            || h > self.size
            || image.premul.len() < (w * h * 4) as usize
        {
            return false;
        }
        if let Some((group, layer, x, y)) = self.take_hole(w, h) {
            self.upload(ctx.queue, group, layer, x, y, image);
            self.slots.push(Slot {
                costume,
                mip,
                group,
                layer,
                x,
                y,
                w,
                h,
            });
            return true;
        }
        for group in 0..self.groups.len() {
            if let Some((layer, x, y)) = self.shelf(group, w, h) {
                self.upload(ctx.queue, group, layer, x, y, image);
                self.slots.push(Slot {
                    costume,
                    mip,
                    group,
                    layer,
                    x,
                    y,
                    w,
                    h,
                });
                return true;
            }
        }
        false
    }

    fn take_hole(&mut self, w: u32, h: u32) -> Option<(usize, u32, u32, u32)> {
        let index = self
            .holes
            .iter()
            .position(|hole| hole.w >= w && hole.h >= h)?;
        let hole = self.holes.swap_remove(index);
        if hole.w > w {
            self.holes.push(Hole {
                group: hole.group,
                layer: hole.layer,
                x: hole.x + w,
                y: hole.y,
                w: hole.w - w,
                h,
            });
        }
        if hole.h > h {
            self.holes.push(Hole {
                group: hole.group,
                layer: hole.layer,
                x: hole.x,
                y: hole.y + h,
                w: hole.w,
                h: hole.h - h,
            });
        }
        Some((hole.group, hole.layer, hole.x, hole.y))
    }

    fn shelf(&mut self, group: usize, w: u32, h: u32) -> Option<(u32, u32, u32)> {
        let size = self.size;
        let layers = &mut self.groups[group].layers;
        for (index, layer) in layers.iter_mut().enumerate() {
            for shelf in &mut layer.shelves {
                if shelf.h >= h && shelf.x + w <= size {
                    let x = shelf.x;
                    shelf.x += w;
                    return Some((index as u32, x, shelf.y));
                }
            }
            if layer.used_y + h <= size {
                let y = layer.used_y;
                layer.shelves.push(Shelf { y, h, x: w });
                layer.used_y += h;
                return Some((index as u32, 0, y));
            }
        }
        None
    }

    fn upload(
        &mut self,
        queue: &wgpu::Queue,
        group: usize,
        layer: u32,
        x: u32,
        y: u32,
        image: &Decoded,
    ) {
        let tight = (image.width * 4) as usize;
        let stride = tight.div_ceil(256) * 256;
        let rows = image.height as usize;
        self.pad.clear();
        self.pad.resize(stride * rows, 0);
        for row in 0..rows {
            let from = row * tight;
            let to = row * stride;
            self.pad[to..to + tight].copy_from_slice(&image.premul[from..from + tight]);
        }
        let texture = self.groups[group].texture.clone();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            &self.pad,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride as u32),
                rows_per_image: Some(image.height),
            },
            wgpu::Extent3d {
                width: image.width,
                height: image.height,
                depth_or_array_layers: 1,
            },
        );
    }

    fn add_group(&mut self, ctx: &UploadCtx<'_>) {
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ez-render/atlas"),
            size: wgpu::Extent3d {
                width: self.size,
                height: self.size,
                depth_or_array_layers: self.layer_count,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("ez-render/atlas-view"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let bind = bind_group(ctx, &view);
        self.groups.push(GpuGroup {
            texture,
            view,
            bind,
            layers: (0..self.layer_count)
                .map(|_| PackLayer {
                    shelves: Vec::new(),
                    used_y: 0,
                })
                .collect(),
            bind_epoch: ctx.epoch,
        });
    }

    fn rebind(&mut self, ctx: &UploadCtx<'_>, index: usize) {
        let view = self.groups[index].view.clone();
        let bind = bind_group(ctx, &view);
        let group = &mut self.groups[index];
        group.bind = bind;
        group.bind_epoch = ctx.epoch;
    }

    fn pop_empty_tail(&mut self) {
        while self.groups.len() > 1 {
            let last = self.groups.len() - 1;
            if self.slots.iter().any(|slot| slot.group == last) {
                break;
            }
            self.groups.pop();
            self.holes.retain(|hole| hole.group != last);
        }
    }
}

fn slot_hole(slot: &Slot) -> Hole {
    Hole {
        group: slot.group,
        layer: slot.layer,
        x: slot.x,
        y: slot.y,
        w: slot.w,
        h: slot.h,
    }
}

fn bind_group(ctx: &UploadCtx<'_>, view: &wgpu::TextureView) -> wgpu::BindGroup {
    ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ez-render/frame"),
        layout: ctx.layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: ctx.uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(ctx.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: ctx.storage.as_entire_binding(),
            },
        ],
    })
}
