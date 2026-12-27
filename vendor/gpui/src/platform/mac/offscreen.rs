use super::{InstanceBufferPool, MetalRenderer};
use crate::{
    AtlasKey, Bounds, ContentMask, DevicePixels, Hsla, ImageId, Path, Pixels, PlatformAtlas,
    PrimitiveBatch, Quad, RenderImageParams, Scene, Size, TextureBytes, WindowDisplayLink, point,
    px, size,
};
use anyhow::{Context as _, Result};
use block::ConcreteBlock;
use objc::rc::autoreleasepool;
use parking_lot::Mutex;
use std::{
    borrow::Cow,
    ffi::c_void,
    sync::{Arc, atomic::Ordering, mpsc},
    time::Duration,
};

const GPU_DEADLINE: Duration = Duration::from_secs(20);

#[allow(missing_docs)]
pub enum OffscreenItem {
    Path(Path<Pixels>, Hsla),
    Quad(Bounds<Pixels>, Hsla),
}

#[allow(missing_docs)]
pub struct OffscreenFrame {
    pub bgra: Vec<u8>,
    pub path_batches: usize,
}

#[allow(missing_docs)]
#[derive(Default)]
pub struct OffscreenDisplayLink(WindowDisplayLink);

#[allow(missing_docs)]
impl OffscreenDisplayLink {
    pub fn main_display() -> u32 {
        core_graphics::display::CGDisplay::main().id
    }

    pub fn has_screen() -> bool {
        core_graphics::display::CGDisplay::main().is_active()
    }

    pub fn show(&mut self, visible_on: Option<u32>) {
        self.0.start(visible_on, std::ptr::null_mut(), no_frame);
    }

    pub fn hide(&mut self) {
        self.0.stop();
    }

    pub fn redraw(&mut self, visible_on: Option<u32>, during: impl FnOnce(&mut Self)) {
        self.0.pause();
        during(self);
        self.0.resume(visible_on, std::ptr::null_mut(), no_frame);
    }

    pub fn made(&self) -> usize {
        self.0.made()
    }

    pub fn running_on(&self) -> Option<u32> {
        self.0.running_on()
    }
}

unsafe extern "C" fn no_frame(_: *mut c_void) {}

#[allow(missing_docs)]
pub struct OffscreenRenderer {
    renderer: MetalRenderer,
    size: Size<DevicePixels>,
}

#[allow(missing_docs)]
impl OffscreenRenderer {
    pub fn new(width: u32, height: u32) -> Option<Self> {
        if !metal::Device::system_default()
            .is_some_and(|device| device.supports_family(metal::MTLGPUFamily::Apple7))
        {
            return None;
        }
        let mut renderer = MetalRenderer::new(Arc::new(Mutex::new(InstanceBufferPool::default())));
        let size = size(DevicePixels(width as i32), DevicePixels(height as i32));
        renderer.update_drawable_size(size);
        Some(Self { renderer, size })
    }

    pub fn msaa_memoryless(&self) -> bool {
        self.renderer.path_msaa_memoryless
    }

    pub fn needs_repair(&self) -> bool {
        self.renderer.needs_repair()
    }

    pub fn mark_frame_failed(&mut self) {
        self.renderer
            .path_msaa_failed
            .store(true, Ordering::Release);
    }

    pub fn keep_msaa_in_memory(&mut self) {
        self.renderer.path_msaa_memoryless = false;
        self.renderer.update_drawable_size(self.size);
    }

    pub fn shown_on(&mut self, visible_on: Option<u32>) {
        self.renderer.shown_on(visible_on);
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.size = size(DevicePixels(width as i32), DevicePixels(height as i32));
        self.renderer.update_drawable_size(self.size);
    }

    pub fn present(&mut self, items: Vec<OffscreenItem>) {
        let scene = self.scene(items);
        autoreleasepool(|| self.renderer.draw(&scene));
    }

    pub fn instance_buffer_bytes(&self) -> usize {
        self.renderer.instance_buffer_pool.lock().buffer_size
    }

    pub fn texture_bytes(&self) -> TextureBytes {
        self.renderer.texture_bytes()
    }

    pub fn single_sample_texture_bytes(&self) -> u64 {
        self.new_target(metal::MTLTextureUsage::RenderTarget | metal::MTLTextureUsage::ShaderRead)
            .allocated_size()
    }

    pub fn add_atlas_image(&mut self, width: u32, height: u32) -> Result<()> {
        let key = AtlasKey::Image(RenderImageParams {
            image_id: ImageId(0),
            frame_index: 0,
        });
        let tile = size(DevicePixels(width as i32), DevicePixels(height as i32));
        let bytes = vec![0u8; width as usize * height as usize * 4];
        self.renderer
            .sprite_atlas
            .get_or_insert_with(&key, &mut || {
                Ok(Some((tile, Cow::Borrowed(bytes.as_slice()))))
            })?;
        Ok(())
    }

    fn scene(&self, items: Vec<OffscreenItem>) -> Scene {
        let everything = ContentMask {
            bounds: Bounds {
                origin: point(px(0.), px(0.)),
                size: size(
                    px(self.size.width.0 as f32),
                    px(self.size.height.0 as f32),
                ),
            },
        };
        let mut scene = Scene::default();
        for item in items {
            match item {
                OffscreenItem::Path(mut path, color) => {
                    path.content_mask = everything.clone();
                    path.color = color.into();
                    scene.insert_primitive(path.scale(1.));
                }
                OffscreenItem::Quad(bounds, color) => scene.insert_primitive(Quad {
                    bounds: bounds.scale(1.),
                    content_mask: everything.scale(1.),
                    background: color.into(),
                    ..Default::default()
                }),
            }
        }
        scene.finish();
        scene
    }

    pub fn render(&mut self, items: Vec<OffscreenItem>) -> Result<OffscreenFrame> {
        autoreleasepool(|| self.render_in_a_pool(items))
    }

    fn render_in_a_pool(&mut self, items: Vec<OffscreenItem>) -> Result<OffscreenFrame> {
        let width = self.size.width.0 as u64;
        let height = self.size.height.0 as u64;
        let scene = self.scene(items);
        self.renderer.repair_failed_frame();
        let path_batches = scene
            .batches()
            .filter(|batch| matches!(batch, PrimitiveBatch::Paths(_)))
            .count();

        let target = self.new_target(metal::MTLTextureUsage::RenderTarget);
        let mut instance_buffer = self
            .renderer
            .instance_buffer_pool
            .lock()
            .acquire(&self.renderer.device);
        let command_buffer =
            self.renderer
                .draw_primitives(&scene, &mut instance_buffer, &target, self.size)?;
        let blit = command_buffer.new_blit_command_encoder();
        blit.synchronize_resource(&target);
        blit.end_encoding();
        self.renderer.watch_for_failure(&command_buffer, &scene);
        let (done, finished) = mpsc::channel();
        let block = ConcreteBlock::new(move |_: &metal::CommandBufferRef| {
            done.send(()).ok();
        })
        .copy();
        command_buffer.add_completed_handler(&block);
        command_buffer.commit();
        finished
            .recv_timeout(GPU_DEADLINE)
            .context("the GPU did not finish in time")?;
        anyhow::ensure!(
            command_buffer.status() == metal::MTLCommandBufferStatus::Completed,
            "the GPU reported an error"
        );

        let mut bgra = vec![0u8; (width * height * 4) as usize];
        target.get_bytes(
            bgra.as_mut_ptr() as *mut c_void,
            width * 4,
            metal::MTLRegion::new_2d(0, 0, width, height),
            0,
        );
        Ok(OffscreenFrame { bgra, path_batches })
    }

    fn new_target(&self, usage: metal::MTLTextureUsage) -> metal::Texture {
        let descriptor = metal::TextureDescriptor::new();
        descriptor.set_width(self.size.width.0 as u64);
        descriptor.set_height(self.size.height.0 as u64);
        descriptor.set_pixel_format(metal::MTLPixelFormat::BGRA8Unorm);
        descriptor.set_usage(usage);
        self.renderer.device.new_texture(&descriptor)
    }
}
