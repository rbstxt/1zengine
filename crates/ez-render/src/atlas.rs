//! コスチュームを 1 つのテクスチャ配列へ詰める。
//!
//! 同じ絵でも、描く大きさの段（`level`）ごとに別の場所を使う。一度載せた絵は、場所が足りなく
//! なるまで残す。足りなくなったら、最後に使ったのが一番古い層をまるごと空ける。

use crate::raster::Decoded;
use std::collections::HashMap;

/// 1 枚のコスチュームが取りうる段の数。`-LEVEL_OFFSET ..= 20` を入れる。
const LEVELS: usize = 27;
const LEVEL_OFFSET: i16 = 6;
const NONE: u32 = u32::MAX;
const SIDE: u32 = 2048;
/// ここまでは古い層を空けずに増やす。2048×2048 の 16 層で 256MB。
pub(crate) const SOFT_LAYERS: u32 = 16;
/// 1 フレームで使う絵だけで埋まったときに増やせる上限。
const HARD_LAYERS: u32 = 64;

/// シェーダーが読む、載せた場所 1 つの情報。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct AtlasItem {
    /// 層、幅、高さ、0。
    pub place: [u32; 4],
    /// xy = 層の中の原点、zw = 層の一辺。
    pub origin: [f32; 4],
    pub crop: [f32; 4],
    /// xy = 回転の中心、zw = 等倍の大きさ。どちらもステージ座標。
    pub center_size: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<AtlasItem>() == 64);

struct Shelf {
    y: u32,
    h: u32,
    x: u32,
}

#[derive(Default)]
struct Layer {
    shelves: Vec<Shelf>,
    used_y: u32,
    last_used: u64,
    slots: Vec<u32>,
    texels: u64,
}

#[derive(Clone, Copy)]
struct Owner {
    tile: Option<[i32; 2]>,
    costume: u32,
    level: usize,
    layer: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

pub struct Atlas {
    texture: wgpu::Texture,
    pub bordered: bool,
    side: u32,
    max_layers: u32,
    layers: Vec<Layer>,
    items: Vec<AtlasItem>,
    owners: Vec<Owner>,
    coverage: Vec<super::fill::Coverage>,
    free: Vec<u32>,
    table: Vec<[u32; LEVELS]>,
    frame: u64,
    dirty: std::ops::Range<usize>,
    tiles: HashMap<(u32, usize, [i32; 2]), u32>,
}

fn level_index(level: i16) -> usize {
    (level + LEVEL_OFFSET).clamp(0, LEVELS as i16 - 1) as usize
}

impl Atlas {
    pub fn new(device: &wgpu::Device) -> Self {
        let limits = device.limits();
        let side = limits.max_texture_dimension_2d.clamp(1, SIDE);
        let max_layers = limits.max_texture_array_layers.clamp(1, HARD_LAYERS);
        let count = 2.min(max_layers);
        Self {
            bordered: false,
            texture: create_texture(device, side, count),
            side,
            max_layers,
            layers: (0..count).map(|_| Layer::default()).collect(),
            items: Vec::new(),
            owners: Vec::new(),
            coverage: Vec::new(),
            free: Vec::new(),
            table: Vec::new(),
            frame: 1,
            dirty: 0..0,
            tiles: HashMap::new(),
        }
    }

    #[cfg(test)]
    pub fn limit_for_test(&mut self) {
        self.max_layers = 2;
        self.side = 16;
    }
    pub fn side(&self) -> u32 {
        self.side
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    pub fn changed(&self) -> bool {
        !self.dirty.is_empty()
    }

    pub fn find_core(&mut self, slot: u32, image: &Decoded) {
        self.coverage[slot as usize].find_core(image, self.items[slot as usize].crop);
    }

    pub fn coverage(&self, slot: u32) -> &super::fill::Coverage {
        &self.coverage[slot as usize]
    }

    pub fn items(&self) -> &[AtlasItem] {
        &self.items
    }

    pub fn take_dirty(&mut self) -> std::ops::Range<usize> {
        std::mem::take(&mut self.dirty)
    }

    /// 1 枚のコスチュームを引き直せるように、通常参照とタイル参照だけを外す。
    /// 棚の場所は再利用できないが、層を追い出すときにまとめて片付く。
    pub fn reset_costume(&mut self, costume: u32) {
        if let Some(levels) = self.table.get_mut(costume as usize) {
            levels.fill(NONE);
        }
        self.tiles.retain(|&(owner, _, _), _| owner != costume);
    }

    /// コスチュームが入れ替わったので、全部を空にする。
    pub fn reset(&mut self, costumes: usize) {
        for layer in &mut self.layers {
            *layer = Layer::default();
        }
        self.bordered = false;
        self.items.clear();
        self.owners.clear();
        self.coverage.clear();
        self.free.clear();
        self.tiles.clear();
        self.table.clear();
        self.table.resize(costumes, [NONE; LEVELS]);
        self.dirty = 0..0;
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
    }

    pub fn find(&mut self, costume: u32, level: i16) -> Option<u32> {
        let slot = self.table.get(costume as usize)?[level_index(level)];
        if slot == NONE {
            return None;
        }
        let layer = self.owners[slot as usize].layer;
        self.layers[layer as usize].last_used = self.frame;
        Some(slot)
    }

    pub fn tile(&mut self, costume: u32, level: i16, xy: [i32; 2]) -> Option<u32> {
        let slot = *self.tiles.get(&(costume, level_index(level), xy))?;
        self.layers[self.owners[slot as usize].layer as usize].last_used = self.frame;
        Some(slot)
    }

    /// 絵を載せて場所の番号を返す。このフレームで使っている絵は消さない。
    /// テクスチャを作り直したときは、`texture` が新しいものに変わる。
    pub fn insert(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        costume: u32,
        key: (i16, Option<[i32; 2]>),
        center_size: [f32; 4],
        image: &Decoded,
    ) -> Option<u32> {
        let (level, tile) = key;
        let (w, h) = (image.width, image.height);
        if w == 0
            || h == 0
            || w > self.side
            || h > self.side
            || image.premul.len() < (w * h * 4) as usize
            || costume as usize >= self.table.len()
        {
            return None;
        }
        let [width, height] = self.allocation([w, h], self.bordered);
        let (layer, x, y) = loop {
            if let Some(place) = self.fit(width, height) {
                break place;
            }
            let count = self.layers.len() as u32;
            if count < SOFT_LAYERS.min(self.max_layers) {
                self.grow(device, queue);
            } else if !self.evict() {
                if count >= self.max_layers {
                    return None;
                }
                self.grow(device, queue);
            }
        };
        let dx = (width - w) / 2;
        let dy = (height - h) / 2;
        if [width, height] == [w, h] {
            self.upload(queue, layer, x, y, image);
        } else {
            let padded = border(image, width, height);
            self.upload(queue, layer, x, y, &padded);
        }

        let side = self.texture.width() as f32;
        let item = AtlasItem {
            place: [layer, w, h, 0],
            origin: [(x + dx) as f32, (y + dy) as f32, side, side],
            crop: {
                let mut crop = image.crop();
                if tile.is_some() && crop[2] > 0. {
                    let pad = 1. / w as f32;
                    crop[0] = crop[0].max(pad);
                    crop[1] = crop[1].max(pad);
                    crop[2] = crop[2].min(1. - pad);
                    crop[3] = crop[3].min(1. - pad);
                }
                crop
            },
            center_size,
        };
        let level = level_index(level);
        let owner = Owner {
            tile,
            costume,
            level,
            layer,
            x,
            y,
            width,
            height,
        };
        let coverage = super::fill::Coverage::new(image, item.crop);
        let slot = if let Some(slot) = self.free.pop() {
            self.coverage[slot as usize] = coverage;
            self.items[slot as usize] = item;
            self.owners[slot as usize] = owner;
            slot
        } else {
            self.items.push(item);
            self.coverage.push(coverage);
            self.owners.push(owner);
            self.items.len() as u32 - 1
        };
        if let Some(xy) = tile {
            self.tiles.insert((costume, level, xy), slot);
        } else {
            self.table[costume as usize][level] = slot;
        }
        let entry = &mut self.layers[layer as usize];
        entry.slots.push(slot);
        entry.last_used = self.frame;
        entry.texels += u64::from(width) * u64::from(height);
        let i = slot as usize;
        if self.dirty.is_empty() {
            self.dirty = i..i + 1;
        } else {
            self.dirty.start = self.dirty.start.min(i);
            self.dirty.end = self.dirty.end.max(i + 1);
        }
        Some(slot)
    }

    /// 同じ寸法の場所へ、変わったコスチュームの絵だけを入れ直す。
    pub fn replace(
        &mut self,
        queue: &wgpu::Queue,
        slot: u32,
        costume: u32,
        center_size: [f32; 4],
        image: &Decoded,
    ) -> bool {
        let Some(owner) = self.owners.get(slot as usize).copied() else {
            return false;
        };
        let (w, h) = (image.width, image.height);
        if owner.costume != costume
            || w == 0
            || h == 0
            || self.items[slot as usize].place[1] != w
            || self.items[slot as usize].place[2] != h
            || image.premul.len() < (w * h * 4) as usize
        {
            return false;
        }
        if [owner.width, owner.height] == [w, h] {
            self.upload(queue, owner.layer, owner.x, owner.y, image);
        } else {
            let padded = border(image, owner.width, owner.height);
            self.upload(queue, owner.layer, owner.x, owner.y, &padded);
        }
        let dx = (owner.width - w) / 2;
        let dy = (owner.height - h) / 2;
        let side = self.texture.width() as f32;
        let mut crop = image.crop();
        if owner.tile.is_some() && crop[2] > 0. {
            let pad = 1. / w as f32;
            crop[0] = crop[0].max(pad);
            crop[1] = crop[1].max(pad);
            crop[2] = crop[2].min(1. - pad);
            crop[3] = crop[3].min(1. - pad);
        }
        let item = AtlasItem {
            place: [owner.layer, w, h, 0],
            origin: [(owner.x + dx) as f32, (owner.y + dy) as f32, side, side],
            crop,
            center_size,
        };
        self.items[slot as usize] = item;
        self.coverage[slot as usize] = super::fill::Coverage::new(image, item.crop);
        if owner.tile.is_none() {
            self.table[costume as usize][owner.level] = slot;
        }
        let index = slot as usize;
        if self.dirty.is_empty() {
            self.dirty = index..index + 1;
        } else {
            self.dirty.start = self.dirty.start.min(index);
            self.dirty.end = self.dirty.end.max(index + 1);
        }
        self.layers[owner.layer as usize].last_used = self.frame;
        true
    }

    /// 載せてある画素数と、確保してある画素数。
    pub fn texels(&self) -> (u64, u64) {
        let used = self.layers.iter().map(|layer| layer.texels).sum();
        let layer = u64::from(self.side) * u64::from(self.side);
        (used, layer * self.layers.len() as u64)
    }

    fn fit(&mut self, w: u32, h: u32) -> Option<(u32, u32, u32)> {
        fit(&mut self.layers, self.side, w, h)
    }

    fn allocation(&self, size: [u32; 2], bordered: bool) -> [u32; 2] {
        // 層の端ではサンプラーが止めるので、その側の余白は要らない。
        if bordered {
            size.map(|n| (n + 2).min(self.side))
        } else {
            size
        }
    }

    pub fn planned_layers(
        &self,
        bordered: bool,
        sizes: impl Iterator<Item = [u32; 2]>,
    ) -> Option<u32> {
        let mut layers = Vec::new();
        for size in sizes {
            let [w, h] = self.allocation(size, bordered);
            if fit(&mut layers, self.side, w, h).is_none() {
                if layers.len() >= SOFT_LAYERS.min(self.max_layers) as usize {
                    return None;
                }
                layers.push(Layer::default());
                fit(&mut layers, self.side, w, h)?;
            }
        }
        Some(layers.len().max(1) as u32)
    }

    pub fn reserve(&mut self, device: &wgpu::Device, count: u32) {
        self.reset(self.table.len());
        self.layers.resize_with(count as usize, Layer::default);
        if self.texture.depth_or_array_layers() != count {
            self.texture = create_texture(device, self.side, count);
        }
    }

    pub fn item_mut(&mut self, slot: u32) -> &mut AtlasItem {
        &mut self.items[slot as usize]
    }

    fn evict(&mut self) -> bool {
        let frame = self.frame;
        let Some(layer) = self
            .layers
            .iter_mut()
            .filter(|layer| layer.last_used < frame)
            .min_by_key(|layer| layer.last_used)
        else {
            return false;
        };
        let old = std::mem::take(layer);
        for slot in old.slots {
            let owner = self.owners[slot as usize];
            if let Some(xy) = owner.tile {
                self.tiles.remove(&(owner.costume, owner.level, xy));
            } else {
                self.table[owner.costume as usize][owner.level] = NONE;
            }
            self.free.push(slot);
        }
        true
    }

    fn grow(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let old = self.layers.len() as u32;
        let count = (old * 2).min(self.max_layers);
        let texture = create_texture(device, self.side, count);
        // このあとの `write_texture` より先に済ませるため、ここで送る。
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ez-render/atlas-grow"),
        });
        encoder.copy_texture_to_texture(
            self.texture.as_image_copy(),
            texture.as_image_copy(),
            wgpu::Extent3d {
                width: self.side,
                height: self.side,
                depth_or_array_layers: old,
            },
        );
        queue.submit([encoder.finish()]);
        self.texture = texture;
        self.layers.resize_with(count as usize, Layer::default);
    }

    fn upload(&mut self, queue: &wgpu::Queue, layer: u32, x: u32, y: u32, image: &Decoded) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            &image.premul,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(image.width * 4),
                rows_per_image: Some(image.height),
            },
            wgpu::Extent3d {
                width: image.width,
                height: image.height,
                depth_or_array_layers: 1,
            },
        );
    }
}

fn create_texture(device: &wgpu::Device, side: u32, layers: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ez-render/atlas"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn fit(layers: &mut [Layer], side: u32, w: u32, h: u32) -> Option<(u32, u32, u32)> {
    // 高さが近い棚だけに入れる。低い絵で高い棚を埋めると、すき間が大きくなる。
    for (index, layer) in layers.iter_mut().enumerate() {
        for shelf in &mut layer.shelves {
            if shelf.h >= h && shelf.h <= h + h / 2 + 8 && shelf.x + w <= side {
                let x = shelf.x;
                shelf.x += w;
                return Some((index as u32, x, shelf.y));
            }
        }
    }
    for (index, layer) in layers.iter_mut().enumerate() {
        if layer.used_y + h <= side {
            let y = layer.used_y;
            layer.shelves.push(Shelf { y, h, x: w });
            layer.used_y += h;
            return Some((index as u32, 0, y));
        }
    }
    None
}

fn border(image: &Decoded, width: u32, height: u32) -> Decoded {
    let left = (width - image.width) / 2;
    let top = (height - image.height) / 2;
    let stride = image.width as usize * 4;
    let mut premul = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let start = y.saturating_sub(top).min(image.height - 1) as usize * stride;
        let row = &image.premul[start..start + stride];
        if left > 0 {
            premul.extend_from_slice(&row[..4]);
        }
        premul.extend_from_slice(row);
        if width > image.width {
            premul.extend_from_slice(&row[stride - 4..]);
        }
    }
    Decoded {
        width,
        height,
        premul,
    }
}
