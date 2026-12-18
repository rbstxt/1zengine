//! Offscreen wgpu rendering of a [`StageRenderer`] into an RGBA8 buffer.
//!
//! This is the exact GPU path the desktop app uses ([`GpuStageRenderer::render_to_view`]) but
//! driven from a private, headless device, so tests and the `stage_parity` example can capture
//! real GPU frames on machines with no window (CI runners with a software Vulkan/GL adapter).
//!
//! Reference for the render pass itself: `scratch-render src/RenderWebGL.js:940-980`.

use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use crate::renderer::{GpuStageRenderer, StageRenderer};

/// Minimal executor: every wgpu native future resolves on the first poll or on a blocking
/// device wait, so a no-op waker plus spin is sufficient and avoids a runtime dependency.
fn block_on<F: Future>(future: F) -> F::Output {
    struct ThreadWaker;
    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {}
        fn wake_by_ref(self: &Arc<Self>) {}
    }
    let waker = Waker::from(Arc::new(ThreadWaker));
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::yield_now();
    }
}

/// A headless wgpu device holding a [`GpuStageRenderer`].
pub struct HeadlessGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: GpuStageRenderer,
    adapter_info: wgpu::AdapterInfo,
}

impl HeadlessGpu {
    /// Create a device from the first adapter that accepts a device request.
    ///
    /// `WGPU_BACKEND` restricts the backends (for example `vulkan` on a Linux runner with
    /// lavapipe). `RUSTWARP_PARITY_ADAPTER` selects an adapter by case-insensitive name substring.
    pub fn new() -> Result<Self, String> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        let backends = wgpu::Backends::from_env().unwrap_or_else(wgpu::Backends::all);
        descriptor.backends = backends;
        let instance = wgpu::Instance::new(descriptor);
        let wanted = std::env::var("RUSTWARP_PARITY_ADAPTER")
            .ok()
            .map(|name| name.to_ascii_lowercase());

        let mut errors = Vec::new();
        let adapters = block_on(instance.enumerate_adapters(backends));
        for adapter in adapters {
            let info = adapter.get_info();
            if let Some(wanted) = &wanted
                && !info.name.to_ascii_lowercase().contains(wanted)
            {
                continue;
            }
            match block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("rw-stage-render/headless"),
                ..Default::default()
            })) {
                Ok((device, queue)) => {
                    let renderer = GpuStageRenderer::new(&device, wgpu::TextureFormat::Rgba8Unorm);
                    return Ok(Self {
                        device,
                        queue,
                        renderer,
                        adapter_info: info,
                    });
                }
                Err(err) => errors.push(format!("{}: {err}", info.name)),
            }
        }
        Err(if errors.is_empty() {
            "no wgpu adapter available".to_owned()
        } else {
            format!("no usable wgpu adapter ({})", errors.join("; "))
        })
    }

    /// Adapter description, for the report header.
    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    /// Render `stage` at `width` × `height` device pixels into a tightly packed RGBA8 buffer.
    ///
    /// Pixels are straight (non-premultiplied) RGBA8, top row first, matching
    /// [`StageRenderer::render_to_rgba8`].
    pub fn render(
        &mut self,
        stage: &mut StageRenderer,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        let (width, height) = (width.max(1), height.max(1));
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rw-stage-render/headless-target"),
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
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rw-stage-render/headless-encoder"),
            });
        self.renderer.render_to_view(
            stage,
            &self.device,
            &self.queue,
            &mut encoder,
            &view,
            width,
            height,
        );

        // `copy_texture_to_buffer` requires 256-byte row alignment.
        let unpadded = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rw-stage-render/headless-readback"),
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
        self.queue.submit([encoder.finish()]);

        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|err| format!("device poll: {err}"))?;
        rx.recv()
            .map_err(|err| format!("readback channel: {err}"))?
            .map_err(|err| format!("map_async: {err}"))?;

        let data = slice
            .get_mapped_range()
            .map_err(|err| format!("mapped range: {err}"))?;
        let mut out = Vec::with_capacity((unpadded * height) as usize);
        for row in 0..height {
            let start = (row * padded) as usize;
            out.extend_from_slice(&data[start..start + unpadded as usize]);
        }
        drop(data);
        buffer.unmap();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::PenAttributes;

    /// Renders the GPU path when an adapter exists and checks it against the CPU reference.
    #[test]
    fn headless_gpu_matches_cpu_reference_for_a_pen_stroke() {
        let mut stage = StageRenderer::default();
        stage.set_background_color(1.0, 1.0, 1.0, 1.0);
        let pen = stage.create_pen_skin();
        stage.pen_line(
            pen,
            PenAttributes {
                color4f: [0.0, 0.5, 0.0, 1.0],
                diameter: 8.0,
            },
            -100.0,
            0.0,
            100.0,
            0.0,
        );
        let Ok(mut gpu) = HeadlessGpu::new() else {
            eprintln!("skipping: no headless wgpu adapter");
            return;
        };
        let cpu = stage.render_to_rgba8(480, 360);
        let gpu_pixels = gpu
            .render(&mut stage, 480, 360)
            .expect("headless GPU render");
        assert_eq!(gpu_pixels.len(), cpu.len());
        // Pen stroke interior is an exact match; only antialiased caps can differ.
        let index = (180 * 480 + 240) * 4;
        assert_eq!(
            &gpu_pixels[index..index + 4],
            &cpu[index..index + 4],
            "GPU and CPU must agree at the pen stroke centre"
        );
    }
}
