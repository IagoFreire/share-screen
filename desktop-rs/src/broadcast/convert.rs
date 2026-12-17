//! BGRA capture to NV12 at the encode size, on the GPU's video processor: scaling and
//! colour conversion in one pass, BT.709 limited range like the viewers decode it.

use anyhow::{Context, Result};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D, ID3D11Device, ID3D11Texture2D, ID3D11VideoContext,
    ID3D11VideoContext1, ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorInputView, ID3D11VideoProcessorOutputView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
    DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::core::Interface;

use super::gpu::Gpu;

/// NV12 pictures the encoder may still be reading while the next ones are written.
const OUTPUT_RING: usize = 4;
/// Input views kept; the capture pool hands out the same two textures until it is rebuilt.
const MAX_INPUT_VIEWS: usize = 8;

/// One converted picture, as a texture of the ring.
#[derive(Clone)]
pub struct Nv12Texture {
    pub texture: ID3D11Texture2D,
    pub width: u32,
    pub height: u32,
}

struct Setup {
    source: (u32, u32),
    output: (u32, u32),
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    outputs: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    /// Input views by the capture texture they wrap.
    inputs: Vec<(usize, ID3D11VideoProcessorInputView)>,
}

pub struct Converter {
    device: ID3D11Device,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext,
    setup: Option<Setup>,
    next: usize,
}

impl Converter {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        Ok(Self {
            device: gpu.device.clone(),
            video_device: gpu.device.cast().context("video device")?,
            video_context: gpu.context.cast().context("video context")?,
            setup: None,
            next: 0,
        })
    }

    /// Converts the `source` part of `texture` into the next NV12 texture of `output` size.
    pub fn convert(
        &mut self,
        texture: &ID3D11Texture2D,
        source: (u32, u32),
        output: (u32, u32),
    ) -> Result<Nv12Texture> {
        let stale = self
            .setup
            .as_ref()
            .is_none_or(|setup| setup.source != source || setup.output != output);
        if stale {
            self.setup = Some(self.build(texture, source, output)?);
            self.next = 0;
        }
        let input = self.input_view(texture)?;
        let setup = self.setup.as_ref().context("no video processor")?;
        let (target, view) = &setup.outputs[self.next % OUTPUT_RING];
        self.next += 1;
        let source_rect = RECT {
            left: 0,
            top: 0,
            right: source.0 as i32,
            bottom: source.1 as i32,
        };
        let streams = [D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: std::mem::ManuallyDrop::new(Some(input)),
            ..Default::default()
        }];
        // SAFETY: every view and the processor belong to this device and outlive the call.
        let result = unsafe {
            self.video_context.VideoProcessorSetStreamSourceRect(
                &setup.processor,
                0,
                true,
                Some(&source_rect),
            );
            self.video_context
                .VideoProcessorBlt(&setup.processor, view, 0, &streams)
        };
        let [stream] = streams;
        drop(std::mem::ManuallyDrop::into_inner(stream.pInputSurface));
        result.context("video processor")?;
        Ok(Nv12Texture {
            texture: target.clone(),
            width: output.0,
            height: output.1,
        })
    }

    fn build(
        &self,
        texture: &ID3D11Texture2D,
        source: (u32, u32),
        output: (u32, u32),
    ) -> Result<Setup> {
        let mut texture_desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: fills a plain struct.
        unsafe { texture.GetDesc(&mut texture_desc) };
        let rate = DXGI_RATIONAL {
            Numerator: 60,
            Denominator: 1,
        };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: texture_desc.Width.max(source.0),
            InputHeight: texture_desc.Height.max(source.1),
            OutputFrameRate: rate,
            OutputWidth: output.0,
            OutputHeight: output.1,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: plain calls on our own device with structs that live through them.
        let (enumerator, processor) = unsafe {
            let enumerator = self.video_device.CreateVideoProcessorEnumerator(&content)?;
            let processor = self.video_device.CreateVideoProcessor(&enumerator, 0)?;
            if let Ok(context1) = self.video_context.cast::<ID3D11VideoContext1>() {
                context1.VideoProcessorSetStreamColorSpace1(
                    &processor,
                    0,
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                );
                context1.VideoProcessorSetOutputColorSpace1(
                    &processor,
                    DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
                );
            }
            self.video_context.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            // No driver "enhancements": they cost time and change the picture.
            self.video_context
                .VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            (enumerator, processor)
        };
        let outputs = (0..OUTPUT_RING)
            .map(|_| self.output_texture(&enumerator, output))
            .collect::<Result<Vec<_>>>()?;
        Ok(Setup {
            source,
            output,
            enumerator,
            processor,
            outputs,
            inputs: Vec::new(),
        })
    }

    fn output_texture(
        &self,
        enumerator: &ID3D11VideoProcessorEnumerator,
        size: (u32, u32),
    ) -> Result<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
            },
        };
        let mut texture = None;
        let mut view = None;
        // SAFETY: out-parameters owned here.
        unsafe {
            self.device
                .CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = texture.context("NV12 texture")?;
            self.video_device.CreateVideoProcessorOutputView(
                &texture,
                enumerator,
                &view_desc,
                Some(&mut view),
            )?;
            Ok((texture, view.context("output view")?))
        }
    }

    fn input_view(&mut self, texture: &ID3D11Texture2D) -> Result<ID3D11VideoProcessorInputView> {
        let setup = self.setup.as_mut().context("no video processor")?;
        let key = texture.as_raw() as usize;
        if let Some((_, view)) = setup.inputs.iter().find(|(raw, _)| *raw == key) {
            return Ok(view.clone());
        }
        let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: 0,
                },
            },
        };
        let mut view = None;
        // SAFETY: out-parameter owned here; the texture is alive.
        unsafe {
            self.video_device.CreateVideoProcessorInputView(
                texture,
                &setup.enumerator,
                &desc,
                Some(&mut view),
            )?;
        }
        let view: ID3D11VideoProcessorInputView = view.context("input view")?;
        if setup.inputs.len() >= MAX_INPUT_VIEWS {
            setup.inputs.clear();
        }
        setup.inputs.push((key, view.clone()));
        Ok(view)
    }
}
