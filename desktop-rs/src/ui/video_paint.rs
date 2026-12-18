//! Draws the live's picture on the graphics card: the decoder's NV12 planes go up as two
//! textures (a quarter of the bytes RGBA would take) and `video.wgsl` turns them into
//! colour while egui paints, so the processor never touches a pixel.
//!
//! Each live on screen (a tile of the grid, a picture-in-picture window) keeps its own
//! planes under its player's key; every window of the app shares the one renderer.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{Painter, Rect};
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, RenderState, ScreenDescriptor};
use eframe::wgpu;

use crate::player::h264::Picture;

/// Lives in egui's renderer for the app's whole life.
struct VideoRenderer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    planes: HashMap<u64, Planes>,
}

struct Planes {
    size: (u32, u32),
    luma: wgpu::Texture,
    chroma: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

/// Sets the pipeline up; without it (no wgpu) the stage simply shows no picture.
pub fn install(render_state: &RenderState) {
    let renderer = VideoRenderer::new(&render_state.device, render_state.target_format);
    render_state
        .renderer
        .write()
        .callback_resources
        .insert(renderer);
}

/// Paints player `key`'s newest picture into `rect`, uploading `upload`'s planes first
/// when given.
pub fn paint(painter: &Painter, rect: Rect, key: u64, upload: Option<Arc<Picture>>) {
    painter.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        VideoCallback { key, upload },
    ));
}

struct VideoCallback {
    key: u64,
    upload: Option<Arc<Picture>>,
}

impl CallbackTrait for VideoCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(renderer) = resources.get_mut::<VideoRenderer>() else {
            return Vec::new();
        };
        for key in crate::player::take_forgotten() {
            renderer.planes.remove(&key);
        }
        if let Some(picture) = &self.upload {
            renderer.upload(device, queue, self.key, picture);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: eframe::egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(renderer) = resources.get::<VideoRenderer>() else {
            return;
        };
        let Some(planes) = renderer.planes.get(&self.key) else {
            return;
        };
        render_pass.set_pipeline(&renderer.pipeline);
        render_pass.set_bind_group(0, &planes.bind_group, &[]);
        render_pass.draw(0..4, 0..1);
    }
}

fn plane_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            multisampled: false,
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

impl VideoRenderer {
    fn new(device: &wgpu::Device, target: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("janja_video"),
            source: wgpu::ShaderSource::Wgsl(include_str!("video.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("janja_video_planes"),
            entries: &[
                plane_entry(0),
                plane_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("janja_video"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("janja_video"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(if target.is_srgb() {
                    "fs_linear"
                } else {
                    "fs_gamma"
                }),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("janja_video"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            pipeline,
            layout,
            sampler,
            planes: HashMap::new(),
        }
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, key: u64, picture: &Picture) {
        let size = (picture.width as u32, picture.height as u32);
        if self
            .planes
            .get(&key)
            .is_none_or(|planes| planes.size != size)
        {
            let planes = self.create_planes(device, size);
            self.planes.insert(key, planes);
        }
        let Some(planes) = self.planes.get(&key) else {
            return;
        };
        let chroma_size = (size.0.div_ceil(2), size.1.div_ceil(2));
        write_plane(queue, &planes.luma, &picture.luma, size, 1);
        write_plane(queue, &planes.chroma, &picture.chroma, chroma_size, 2);
    }

    fn create_planes(&self, device: &wgpu::Device, size: (u32, u32)) -> Planes {
        let luma = plane_texture(device, "janja_luma", size, wgpu::TextureFormat::R8Unorm);
        let chroma = plane_texture(
            device,
            "janja_chroma",
            (size.0.div_ceil(2), size.1.div_ceil(2)),
            wgpu::TextureFormat::Rg8Unorm,
        );
        let view = |texture: &wgpu::Texture| texture.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("janja_video_planes"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view(&luma)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view(&chroma)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Planes {
            size,
            luma,
            chroma,
            bind_group,
        }
    }
}

fn plane_texture(
    device: &wgpu::Device,
    label: &str,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// `bytes_per_texel` 1 for luma, 2 for the U/V pairs.
fn write_plane(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    bytes: &[u8],
    (width, height): (u32, u32),
    bytes_per_texel: u32,
) {
    let row = width * bytes_per_texel;
    if bytes.len() < (row * height) as usize {
        return;
    }
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(row),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}
